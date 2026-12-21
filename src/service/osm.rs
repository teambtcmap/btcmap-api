use crate::Result;
use reqwest::{Client, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;
use time::OffsetDateTime;
use tracing::info;

pub(crate) const OSM_API_BASE_URL: &str = "https://api.openstreetmap.org/api/0.6";
const OSM_API_USER_AGENT: &str = "btcmap-api/1.0 (https://btcmap.org)";
const OSM_API_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) fn api_client() -> Result<Client> {
    crate::service::http::client_with_timeout_and_user_agent(OSM_API_TIMEOUT, OSM_API_USER_AGENT)
}

#[derive(Deserialize)]
struct OsmElementResponse {
    elements: Vec<OsmElement>,
}

#[allow(dead_code)]
#[derive(Deserialize)]
pub struct OsmElement {
    pub r#type: String,
    pub id: i64,
    pub visible: Option<bool>,
    pub tags: Option<HashMap<String, String>>,
    pub user: String,
    pub uid: i64,
}

impl OsmElement {
    pub fn tag(&self, name: &str, default: &str) -> String {
        match &self.tags {
            Some(tags) => tags.get(name).map(|it| it.into()).unwrap_or(default.into()),
            None => default.into(),
        }
    }
}

pub async fn get_element(element_type: &str, element_id: i64) -> Result<Option<OsmElement>> {
    let url = format!("{OSM_API_BASE_URL}/{element_type}s.json?{element_type}s={element_id}");
    info!(url, "Querying OSM");
    let res = api_client()?.get(&url).send().await?;
    info!(request_url = url, response_status = ?res.status(), "Got response from OSM");
    _get_element(res).await
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Center {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Deserialize)]
struct FullElementResponse {
    elements: Vec<FullElement>,
}

#[derive(Deserialize)]
struct FullElement {
    r#type: String,
    lat: Option<f64>,
    lon: Option<f64>,
}

#[allow(dead_code)]
pub async fn get_element_center(element_type: &str, element_id: i64) -> Result<Option<Center>> {
    let client = api_client()?;
    get_element_center_with_client(&client, OSM_API_BASE_URL, element_type, element_id).await
}

pub(crate) async fn get_element_center_with_client(
    client: &Client,
    base_url: &str,
    element_type: &str,
    element_id: i64,
) -> Result<Option<Center>> {
    let url = format!("{base_url}/{element_type}/{element_id}/full.json");
    info!(url, "Querying OSM for element geometry");
    let res = client.get(&url).send().await?;
    let status = res.status();
    info!(request_url = url, response_status = ?status, "Got response from OSM");
    let body = res.bytes().await?;
    parse_full_response(status, &body)
}

fn parse_full_response(status: StatusCode, body: &[u8]) -> Result<Option<Center>> {
    if !status.is_success() {
        return match status {
            StatusCode::NOT_FOUND | StatusCode::GONE => Ok(None),
            _ => Err(format!("Unexpected response status: {status}").into()),
        };
    }
    let response: FullElementResponse = serde_json::from_slice(body)?;
    Ok(center_from_elements(&response.elements))
}

/// Bounding-box midpoint of all nodes referenced by the full element
/// response, matching the legacy `element` table's Overpass-derived center.
fn center_from_elements(elements: &[FullElement]) -> Option<Center> {
    let mut min_lat = f64::INFINITY;
    let mut max_lat = f64::NEG_INFINITY;
    let mut min_lon = f64::INFINITY;
    let mut max_lon = f64::NEG_INFINITY;
    let mut found = false;

    for element in elements {
        if element.r#type != "node" {
            continue;
        }
        let (Some(lat), Some(lon)) = (element.lat, element.lon) else {
            continue;
        };
        min_lat = min_lat.min(lat);
        max_lat = max_lat.max(lat);
        min_lon = min_lon.min(lon);
        max_lon = max_lon.max(lon);
        found = true;
    }

    found.then(|| Center {
        lat: (min_lat + max_lat) / 2.0,
        lon: (min_lon + max_lon) / 2.0,
    })
}

async fn _get_element(res: Response) -> Result<Option<OsmElement>> {
    if res.status().is_success() {
        let mut res: OsmElementResponse = res.json().await?;
        Ok(if res.elements.len() == 1 {
            Some(res.elements.pop().unwrap())
        } else {
            None
        })
    } else {
        match res.status() {
            StatusCode::NOT_FOUND => Ok(None),
            _ => Err(format!("Unexpected response status: {}", res.status()))?,
        }
    }
}

#[derive(Deserialize)]
struct EditingApiUserResponse {
    user: EditingApiUser,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct EditingApiUser {
    pub id: i64,
    pub display_name: String,
    #[serde(with = "time::serde::rfc3339")]
    pub account_created: OffsetDateTime,
    pub description: String,
    pub contributor_terms: ContributorTerms,
    pub img: Option<Img>,
    pub roles: Vec<String>,
    pub changesets: Changesets,
    pub traces: Traces,
    pub blocks: Blocks,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct ContributorTerms {
    pub agreed: bool,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Img {
    pub href: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Changesets {
    pub count: i32,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Traces {
    pub count: i32,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Blocks {
    pub received: BlocksReceived,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct BlocksReceived {
    pub count: i32,
    pub active: i32,
}

impl EditingApiUser {
    #[cfg(test)]
    pub fn mock() -> EditingApiUser {
        EditingApiUser {
            id: 1,
            display_name: "".into(),
            account_created: OffsetDateTime::now_utc(),
            description: "".into(),
            contributor_terms: ContributorTerms { agreed: true },
            img: None,
            roles: vec![],
            changesets: Changesets { count: 0 },
            traces: Traces { count: 0 },
            blocks: Blocks {
                received: BlocksReceived {
                    count: 0,
                    active: 0,
                },
            },
        }
    }
}

pub async fn get_user(id: i64) -> Result<Option<EditingApiUser>> {
    let url = format!("{OSM_API_BASE_URL}/user/{id}.json");
    info!(url, "Querying OSM");
    let res = api_client()?.get(&url).send().await?;
    info!(request_url = url, response_status = ?res.status(), "Got response from OSM");
    _get_user(res).await
}

async fn _get_user(res: Response) -> Result<Option<EditingApiUser>> {
    if res.status().is_success() {
        let res: EditingApiUserResponse = res.json().await?;
        Ok(Some(res.user))
    } else {
        match res.status() {
            StatusCode::NOT_FOUND => Ok(None),
            StatusCode::GONE => Ok(None),
            _ => Err(format!("Unexpected response status: {}", res.status()))?,
        }
    }
}

#[cfg(test)]
mod test {
    use crate::Result;
    use actix_web::test;

    #[test]
    async fn get_element() -> Result<()> {
        //let res_json = r#"
        //{
        //    "version": "0.6",
        //    "generator": "CGImap 0.8.8 (1915379 spike-06.openstreetmap.org)",
        //    "copyright": "OpenStreetMap and contributors",
        //    "attribution": "http://www.openstreetmap.org/copyright",
        //    "license": "http://opendatacommons.org/licenses/odbl/1-0/",
        //    "elements": [
        //      {
        //        "type": "node",
        //        "id": 10016008392,
        //        "lat": 32.6463798,
        //        "lon": -16.9298181,
        //        "timestamp": "2023-10-25T04:04:55Z",
        //        "version": 4,
        //        "changeset": 143092629,
        //        "user": "Rockedf",
        //        "uid": 7522075,
        //        "tags": {
        //          "addr:city": "Funchal",
        //          "addr:housenumber": "47",
        //          "addr:postcode": "9000-645",
        //          "addr:street": "Rua das Virtudes",
        //          "check_date:currency:XBT": "2023-10-25",
        //          "currency:XBT": "yes",
        //          "name": "Monstera Books",
        //          "office": "company",
        //          "opening_hours": "Mo-Fr 09:00-18:00",
        //          "payment:lightning": "yes",
        //          "payment:lightning_contactless": "yes",
        //          "payment:onchain": "yes",
        //          "phone": "+351 916 001 177",
        //          "survey:date": "2023-10-24",
        //          "website": "https://monsterabooks.com"
        //        }
        //      }
        //    ]
        //  }
        //"#;

        //let res = super::_get_element(Builder::new().status(200).body(res_json)?.into()).await;
        //assert!(res.is_ok());
        //let element = res.unwrap();
        //assert!(element.is_some());
        //let element = element.unwrap();
        //assert_eq!("node", element.r#type);
        //assert_eq!(10016008392, element.id);
        Ok(())
    }

    #[actix_web::test]
    async fn get_element_404() -> Result<()> {
        //let res = super::_get_element(Builder::new().status(404).body("")?.into()).await;
        //assert!(res.is_ok());
        //let element = res.unwrap();
        //assert!(element.is_none());
        Ok(())
    }

    #[actix_web::test]
    async fn get_element_unexpected_res_code() -> Result<()> {
        //let res = super::_get_element(Builder::new().status(304).body("")?.into()).await;
        //assert!(res.is_err());
        Ok(())
    }

    #[actix_web::test]
    async fn get_user() -> Result<()> {
        //let res_json = r#"
        //{
        //    "version": "0.6",
        //    "generator": "OpenStreetMap server",
        //    "copyright": "OpenStreetMap and contributors",
        //    "attribution": "http://www.openstreetmap.org/copyright",
        //    "license": "http://opendatacommons.org/licenses/odbl/1-0/",
        //    "user": {
        //      "id": 1,
        //      "display_name": "Steve",
        //      "account_created": "2005-09-13T15:32:57Z",
        //      "description": "",
        //      "contributor_terms": {
        //        "agreed": true
        //      },
        //      "roles": [],
        //      "changesets": {
        //        "count": 1139
        //      },
        //      "traces": {
        //        "count": 23
        //      },
        //      "blocks": {
        //        "received": {
        //          "count": 0,
        //          "active": 0
        //        }
        //      }
        //    }
        //  }
        //"#;

        //let res = super::_get_user(Builder::new().status(200).body(res_json)?.into()).await;
        //assert!(res.is_ok());
        //let user = res.unwrap();
        //assert!(user.is_some());
        //let user = user.unwrap();
        //assert_eq!(1, user.id);
        //assert_eq!(23, user.traces.count);
        Ok(())
    }

    #[actix_web::test]
    async fn get_user_404() -> Result<()> {
        //let res = super::_get_user(Builder::new().status(404).body("")?.into()).await;
        //assert!(res.is_ok());
        //let user = res.unwrap();
        //assert!(user.is_none());
        Ok(())
    }

    #[actix_web::test]
    async fn get_user_unexpected_res_code() -> Result<()> {
        //let res = super::_get_user(Builder::new().status(304).body("")?.into()).await;
        //assert!(res.is_err());
        Ok(())
    }

    #[actix_web::test]
    async fn parse_full_response_centers_way_from_node_bounds() -> Result<()> {
        let body = br#"{
            "version": "0.6",
            "elements": [
                {"type": "node", "id": 1, "lat": 10.0, "lon": 20.0},
                {"type": "node", "id": 2, "lat": 14.0, "lon": 24.0},
                {"type": "way", "id": 100, "nodes": [1, 2]}
            ]
        }"#;
        let center = super::parse_full_response(reqwest::StatusCode::OK, body)?.unwrap();
        assert_eq!(
            super::Center {
                lat: 12.0,
                lon: 22.0
            },
            center
        );
        Ok(())
    }

    #[actix_web::test]
    async fn parse_full_response_centers_relation_across_all_nodes() -> Result<()> {
        let body = br#"{
            "version": "0.6",
            "elements": [
                {"type": "node", "id": 1, "lat": -2.0, "lon": -10.0},
                {"type": "node", "id": 2, "lat": 4.0, "lon": 2.0},
                {"type": "node", "id": 3, "lat": 0.0, "lon": 8.0},
                {"type": "way", "id": 2, "nodes": [1, 2]},
                {"type": "relation", "id": 3, "members": []}
            ]
        }"#;
        let center = super::parse_full_response(reqwest::StatusCode::OK, body)?.unwrap();
        assert_eq!(
            super::Center {
                lat: 1.0,
                lon: -1.0
            },
            center
        );
        Ok(())
    }

    #[actix_web::test]
    async fn parse_full_response_handles_gone_and_missing_nodes() -> Result<()> {
        assert_eq!(
            None,
            super::parse_full_response(reqwest::StatusCode::NOT_FOUND, b"")?
        );
        assert_eq!(
            None,
            super::parse_full_response(reqwest::StatusCode::GONE, b"")?
        );
        let no_nodes = br#"{"elements":[{"type":"way","id":100,"nodes":[]}]}"#;
        assert_eq!(
            None,
            super::parse_full_response(reqwest::StatusCode::OK, no_nodes)?
        );
        assert!(
            super::parse_full_response(reqwest::StatusCode::INTERNAL_SERVER_ERROR, b"").is_err()
        );
        Ok(())
    }
}
