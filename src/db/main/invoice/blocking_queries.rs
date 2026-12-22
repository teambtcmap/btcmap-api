use super::schema::{self, Columns, Invoice, InvoiceStatus};
use crate::Result;
use rusqlite::{named_params, params, Connection};
use uuid::Uuid;

pub fn insert(
    source: impl Into<String>,
    description: impl Into<String>,
    amount_sats: i64,
    payment_hash: impl Into<String>,
    payment_request: impl Into<String>,
    status: InvoiceStatus,
    conn: &Connection,
) -> Result<Invoice> {
    let sql = format!(
        r#"
            INSERT INTO {table} (
                {uuid},
                {source},
                {description},
                {amount_sats},
                {payment_hash},
                {payment_request},
                {status}
            ) VALUES (
                :uuid,
                :source,
                :description,
                :amount_sats,
                :payment_hash,
                :payment_request,
                :status
            )
            RETURNING {projection}
        "#,
        table = schema::TABLE_NAME,
        uuid = Columns::Uuid.as_ref(),
        source = Columns::Source.as_ref(),
        description = Columns::Description.as_ref(),
        amount_sats = Columns::AmountSats.as_ref(),
        payment_hash = Columns::PaymentHash.as_ref(),
        payment_request = Columns::PaymentRequest.as_ref(),
        status = Columns::Status.as_ref(),
        projection = Invoice::projection(),
    );
    let params = named_params! {
        ":uuid": Uuid::new_v4().to_string(),
        ":source": source.into(),
        ":amount_sats": amount_sats,
        ":description": description.into(),
        ":payment_hash": payment_hash.into(),
        ":payment_request": payment_request.into(),
        ":status": status,
    };
    conn.query_row(&sql, params, Invoice::mapper())
        .map_err(Into::into)
}

pub fn select_by_status(status: InvoiceStatus, conn: &Connection) -> Result<Vec<Invoice>> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {status} = ?1
            ORDER BY {updated_at}, {id}
        "#,
        projection = Invoice::projection(),
        table = schema::TABLE_NAME,
        status = Columns::Status.as_ref(),
        updated_at = Columns::UpdatedAt.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.prepare(&sql)?
        .query_map(params![status,], Invoice::mapper())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(Into::into)
}

pub fn select_by_id(id: i64, conn: &Connection) -> Result<Invoice> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {id} = ?1
        "#,
        projection = Invoice::projection(),
        table = schema::TABLE_NAME,
        id = Columns::Id.as_ref(),
    );
    conn.query_row(&sql, params![id], Invoice::mapper())
        .map_err(Into::into)
}

pub fn select_by_uuid(uuid: &str, conn: &Connection) -> Result<Invoice> {
    let sql = format!(
        r#"
            SELECT {projection}
            FROM {table}
            WHERE {uuid} = ?1
        "#,
        projection = Invoice::projection(),
        table = schema::TABLE_NAME,
        uuid = Columns::Uuid.as_ref(),
    );
    conn.query_row(&sql, params![uuid], Invoice::mapper())
        .map_err(Into::into)
}

pub fn set_status(invoice_id: i64, status: InvoiceStatus, conn: &Connection) -> Result<Invoice> {
    let sql = format!(
        r#"
            UPDATE {table}
            SET {status} = ?2
            WHERE {id} = ?1
        "#,
        table = schema::TABLE_NAME,
        status = Columns::Status.as_ref(),
        id = Columns::Id.as_ref(),
    );
    conn.execute(&sql, params![invoice_id, status])?;
    select_by_id(invoice_id, conn)
}

#[cfg(test)]
mod test {
    use crate::{db::main::test::conn, Result};

    #[test]
    fn insert() -> Result<()> {
        let conn = conn();
        let invoice = super::insert(
            "src",
            "desc",
            1,
            "hash",
            "req",
            crate::db::main::invoice::schema::InvoiceStatus::Unpaid,
            &conn,
        )?;
        assert_eq!(invoice, super::select_by_id(invoice.id, &conn)?);
        Ok(())
    }

    #[test]
    fn select_by_status() -> Result<()> {
        let conn = conn();
        let invoice1 = super::insert(
            "src",
            "desc",
            1,
            "hash1",
            "req1",
            crate::db::main::invoice::schema::InvoiceStatus::Unpaid,
            &conn,
        )?;
        let _invoice2 = super::insert(
            "src",
            "desc",
            1,
            "hash2",
            "req2",
            crate::db::main::invoice::schema::InvoiceStatus::Paid,
            &conn,
        )?;
        let unpaid = super::select_by_status(
            crate::db::main::invoice::schema::InvoiceStatus::Unpaid,
            &conn,
        )?;
        assert_eq!(unpaid.len(), 1);
        assert_eq!(unpaid[0].id, invoice1.id);
        Ok(())
    }

    #[test]
    fn select_by_uuid() -> Result<()> {
        let conn = conn();
        let invoice = super::insert(
            "src",
            "desc",
            1,
            "hash",
            "req",
            crate::db::main::invoice::schema::InvoiceStatus::Unpaid,
            &conn,
        )?;
        let found = super::select_by_uuid(&invoice.uuid, &conn)?;
        assert_eq!(found.id, invoice.id);
        Ok(())
    }

    #[test]
    fn updating_uuid_and_source_bumps_updated_at() -> Result<()> {
        let conn = conn();
        let invoice = super::insert(
            "src",
            "desc",
            1,
            "hash",
            "req",
            crate::db::main::invoice::schema::InvoiceStatus::Unpaid,
            &conn,
        )?;
        std::thread::sleep(std::time::Duration::from_millis(10));

        conn.execute(
            "UPDATE invoice SET uuid = ?1, source = ?2 WHERE id = ?3",
            rusqlite::params!["new-uuid", "lnd", invoice.id],
        )?;
        let updated = super::select_by_id(invoice.id, &conn)?;
        assert_eq!("new-uuid", updated.uuid);
        assert_eq!("lnd", updated.source);
        assert!(
            updated.updated_at > invoice.updated_at,
            "changing uuid or source must bump updated_at for sync clients"
        );
        Ok(())
    }

    #[test]
    fn set_status() -> Result<()> {
        let conn = conn();
        let invoice = super::insert(
            "src",
            "desc",
            1,
            "hash",
            "req",
            crate::db::main::invoice::schema::InvoiceStatus::Unpaid,
            &conn,
        )?;
        assert_eq!(
            invoice.status,
            crate::db::main::invoice::schema::InvoiceStatus::Unpaid
        );
        let updated = super::set_status(
            invoice.id,
            crate::db::main::invoice::schema::InvoiceStatus::Paid,
            &conn,
        )?;
        assert_eq!(
            updated.status,
            crate::db::main::invoice::schema::InvoiceStatus::Paid
        );
        Ok(())
    }
}
