//! Checks that the TypeScript bindings tell the truth about optional response
//! fields. serde decides what is sent and ts-rs decides what is documented,
//! from separate attributes, so nothing else notices when they disagree:
//!
//! - `skip_serializing_if` leaves an empty field out, so the binding has to say
//!   `field?: T`, which takes `#[ts(optional)]`
//! - without it an empty field is sent as `null`, so the binding has to say
//!   `field: T | null`
//!
//! Request types aren't covered: whether `null` is accepted is decided in the
//! handlers, not in attributes.

use syn::meta::ParseNestedMeta;
use syn::{Attribute, Expr, Field, Fields, Item, Lit, Token, Type};

use std::path::Path;

#[derive(Default)]
struct Attrs {
    skipped: bool,
    skipped_if_empty: bool,
    ts_optional: bool,
    ts_type: Option<String>,
}

// Reads past the value of an attribute argument, returning it if it is a string
fn read_value(meta: &ParseNestedMeta) -> syn::Result<Option<String>> {
    if meta.input.peek(Token![=]) {
        return Ok(match meta.value()?.parse::<Expr>()? {
            Expr::Lit(expr) => match expr.lit {
                Lit::Str(value) => Some(value.value()),
                _ => None,
            },
            _ => None,
        });
    }
    if meta.input.peek(syn::token::Paren) {
        meta.parse_nested_meta(|nested| read_value(&nested).map(|_| ()))?;
    }
    Ok(None)
}

fn parse_attrs(attrs: &[Attribute]) -> syn::Result<Attrs> {
    let mut res = Attrs::default();
    for attr in attrs {
        let is_serde = attr.path().is_ident("serde");
        if !is_serde && !attr.path().is_ident("ts") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            let value = read_value(&meta)?;
            if is_serde {
                res.skipped |= meta.path.is_ident("skip") || meta.path.is_ident("skip_serializing");
                res.skipped_if_empty |= meta.path.is_ident("skip_serializing_if");
            } else {
                res.skipped |= meta.path.is_ident("skip");
                res.ts_optional |= meta.path.is_ident("optional");
                if meta.path.is_ident("type") {
                    res.ts_type = value;
                }
            }
            Ok(())
        })?;
    }
    Ok(res)
}

fn derives(attrs: &[Attribute], name: &str) -> syn::Result<bool> {
    let mut res = false;
    for attr in attrs.iter().filter(|it| it.path().is_ident("derive")) {
        attr.parse_nested_meta(|meta| {
            res |= meta.path.segments.last().is_some_and(|it| it.ident == name);
            Ok(())
        })?;
    }
    Ok(res)
}

fn is_option(ty: &Type) -> bool {
    matches!(ty, Type::Path(ty) if ty.path.segments.last().is_some_and(|it| it.ident == "Option"))
}

fn field_problem(field: &Field) -> syn::Result<Option<&'static str>> {
    let attrs = parse_attrs(&field.attrs)?;
    if attrs.skipped {
        return Ok(None);
    }
    if attrs.skipped_if_empty && !attrs.ts_optional {
        return Ok(Some(
            "is left out when empty, but its binding is required: add #[ts(optional)]",
        ));
    }
    if attrs.ts_optional && !attrs.skipped_if_empty {
        return Ok(Some(
            "is always sent, but its binding is optional: add #[serde(skip_serializing_if = \"Option::is_none\")] or drop #[ts(optional)]",
        ));
    }
    let hides_null = attrs.ts_type.is_some_and(|it| !it.contains("null"));
    if is_option(&field.ty) && !attrs.skipped_if_empty && hides_null {
        return Ok(Some(
            "is sent as null when empty, but its #[ts(type)] has no `| null`",
        ));
    }
    Ok(None)
}

fn check_items(items: &[Item], problems: &mut Vec<String>) -> syn::Result<usize> {
    let mut checked = 0;
    for item in items {
        let (attrs, name, all_fields): (_, _, Vec<&Fields>) = match item {
            Item::Struct(it) => (&it.attrs, &it.ident, vec![&it.fields]),
            Item::Enum(it) => (
                &it.attrs,
                &it.ident,
                it.variants.iter().map(|it| &it.fields).collect(),
            ),
            Item::Mod(it) => {
                if let Some((_, items)) = &it.content {
                    checked += check_items(items, problems)?;
                }
                continue;
            }
            _ => continue,
        };
        if !derives(attrs, "TS")? || !derives(attrs, "Serialize")? {
            continue;
        }
        checked += 1;
        for field in all_fields.into_iter().flatten() {
            if let Some(problem) = field_problem(field)? {
                let field = field.ident.as_ref().map(|it| it.to_string());
                problems.push(format!("{name}.{} {problem}", field.unwrap_or_default()));
            }
        }
    }
    Ok(checked)
}

fn check_source(source: &str) -> (usize, Vec<String>) {
    let mut problems = vec![];
    let file = syn::parse_file(source).unwrap();
    let checked = check_items(&file.items, &mut problems).unwrap();
    (checked, problems)
}

fn check_dir(dir: &Path) -> (usize, Vec<String>) {
    let mut checked = 0;
    let mut problems = vec![];
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let (dir_checked, dir_problems) = if path.is_dir() {
            check_dir(&path)
        } else if path.extension().is_some_and(|it| it == "rs") {
            check_source(&std::fs::read_to_string(&path).unwrap())
        } else {
            continue;
        };
        checked += dir_checked;
        problems.extend(dir_problems.into_iter().map(|it| {
            if path.is_dir() {
                it
            } else {
                format!("{}: {it}", path.display())
            }
        }));
    }
    (checked, problems)
}

#[test]
fn response_bindings_match_serialization() {
    let (checked, problems) = check_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    assert!(checked > 0, "found no exported response types");
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn accepts_matching_fields() {
    let (checked, problems) = check_source(
        r#"
        #[derive(Serialize, ts_rs::TS)]
        struct Item {
            id: i64,
            #[serde(skip_serializing_if = "Option::is_none", with = "time::serde::rfc3339::option")]
            #[ts(optional, type = "string")]
            omitted: Option<OffsetDateTime>,
            nullable: Option<String>,
            #[ts(type = "number | null")]
            nullable_number: Option<i64>,
            #[serde(skip)]
            #[ts(type = "number")]
            internal: Option<i64>,
        }
        #[derive(Deserialize, ts_rs::TS)]
        struct Args {
            #[ts(optional)]
            name: Option<String>,
        }
        "#,
    );
    assert_eq!(1, checked);
    assert_eq!(Vec::<String>::new(), problems);
}

#[test]
fn reports_mismatched_fields() {
    let (_, problems) = check_source(
        r#"
        #[derive(Serialize, ts_rs::TS)]
        struct Item {
            #[serde(skip_serializing_if = "Option::is_none")]
            omitted: Option<String>,
            #[ts(optional)]
            sent: Option<String>,
            #[ts(type = "number")]
            null: Option<i64>,
        }
        "#,
    );
    let fields: Vec<_> = problems
        .iter()
        .map(|it| it.split(' ').next().unwrap())
        .collect();
    assert_eq!(vec!["Item.omitted", "Item.sent", "Item.null"], fields);
}
