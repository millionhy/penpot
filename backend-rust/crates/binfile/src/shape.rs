//! Typed decoding of the v3 shape documents.
//!
//! `files/<file>/pages/<page>/<shape>.json` carries one shape. The archive
//! writer emits camelCase keys; `app.binfile.v3/read-entry` turns them into
//! kebab-case keywords before malli decoding. This module keeps the JSON
//! keys untouched and applies the parts of `app.binfile.cleaner` that do not
//! need the full shape schema:
//!
//! - `bool-content` becomes `content`
//! - shadow colors gain `refId`/`refFile` from the legacy `id`/`fileId`
//! - shadow colors lose an `id` that is not a UUID
//! - legacy `layout-flex-dir` values become `row-reverse`/`column-reverse`
//!
//! Deferred: `setup-shape` regeneration for the root shape and the
//! `svg-attrs` key restore. Untouched JSON already keeps camelCase keys, so
//! the `svg-attrs` fix is a no-op here.

use serde_json::{Map as JsonMap, Value as Json};
use uuid::Uuid;

use crate::document::{optional_uuid, string_field, uuid_field, DocumentError};
use crate::json::kebabize;

/// The document that holds a page's root shape.
pub const ROOT_SHAPE_ID: Uuid = Uuid::nil();

/// The decoded `files/<file>/pages/<page>/<shape>.json` document.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeDoc {
    pub id: Uuid,
    /// Shape type, for example `rect`, `frame` or `bool`.
    pub kind: String,
    /// `pageId` as written by the exporter.
    pub page_id: Option<Uuid>,
    /// Every other shape field, with kebab-case keys as `read-entry`
    /// produces them.
    pub fields: JsonMap<String, Json>,
}

impl ShapeDoc {
    /// Decode a shape document.
    ///
    /// # Errors
    ///
    /// Returns [`DocumentError`] when the document is not an object or its
    /// `id`/`type`/`pageId` fields are malformed.
    pub fn parse(bytes: &[u8]) -> Result<Self, DocumentError> {
        let value: Json = serde_json::from_slice(bytes).map_err(|_| DocumentError::Json)?;
        Self::from_json(&value)
    }

    /// Decode an already parsed shape document.
    ///
    /// # Errors
    ///
    /// Returns [`DocumentError`] when a required field is missing or
    /// malformed.
    pub fn from_json(value: &Json) -> Result<Self, DocumentError> {
        let object = value.as_object().ok_or(DocumentError::Json)?;
        let id = uuid_field(object, &["id"])?;
        let kind = string_field(object, &["type"])?.to_owned();
        let page_id = optional_uuid(object, &["pageId", "page-id"])?;

        let mut fields = object.clone();
        kebabize_map(&mut fields);
        fields.remove("id");
        fields.remove("type");
        fields.remove("page-id");

        clean_pre_decode(&mut fields, &kind);
        clean_post_decode(&mut fields);

        Ok(Self {
            id,
            kind,
            page_id,
            fields,
        })
    }
}

/// `clean-shape-pre-decode` without the schema decode step.
pub(crate) fn clean_pre_decode(fields: &mut JsonMap<String, Json>, kind: &str) {
    if kind == "bool" {
        if let Some(content) = fields.remove("bool-content") {
            if !content.is_null() {
                fields.insert("content".to_owned(), content);
            }
        }
    }
    clean_shadow_refs(fields);
}

/// `clean-shape-post-decode` without `fix-root-shape` and `fix-svg-attrs`.
pub(crate) fn clean_post_decode(fields: &mut JsonMap<String, Json>) {
    fix_shadow_ids(fields);
    fix_legacy_flex_dir(fields);
}

/// Move a legacy shadow color's `id`/`fileId` to `refId`/`refFile` and drop
/// every other key the shadow color schema does not know.
fn clean_shadow_refs(fields: &mut JsonMap<String, Json>) {
    let Some(Json::Array(shadows)) = fields.get_mut("shadow") else {
        return;
    };
    for shadow in shadows.iter_mut() {
        let Json::Object(shadow) = shadow else {
            continue;
        };
        let Some(Json::Object(color)) = shadow.get_mut("color") else {
            continue;
        };
        let mut cleaned = JsonMap::new();
        for key in [
            "opacity", "color", "gradient", "image", "ref-id", "ref-file",
        ] {
            if let Some(value) = color.get(key) {
                cleaned.insert(key.to_owned(), value.clone());
            }
        }
        if let Some(id) = color.get("id") {
            cleaned.insert("ref-id".to_owned(), id.clone());
        }
        if let Some(file) = color.get("file-id") {
            cleaned.insert("ref-file".to_owned(), file.clone());
        }
        *color = cleaned;
    }
}

/// Remove a shadow color `id` that is not a UUID.
fn fix_shadow_ids(fields: &mut JsonMap<String, Json>) {
    let Some(Json::Array(shadows)) = fields.get_mut("shadow") else {
        return;
    };
    for shadow in shadows.iter_mut() {
        let Json::Object(shadow) = shadow else {
            continue;
        };
        let Some(Json::Object(color)) = shadow.get_mut("color") else {
            continue;
        };
        let valid = color
            .get("id")
            .and_then(Json::as_str)
            .is_some_and(|text| Uuid::parse_str(text).is_ok());
        if !valid {
            color.remove("id");
        }
    }
}

/// Rewrite the two legacy flex direction names.
fn fix_legacy_flex_dir(fields: &mut JsonMap<String, Json>) {
    let Some(Json::String(direction)) = fields.get_mut("layout-flex-dir") else {
        return;
    };
    let mapped = match direction.as_str() {
        "reverse-row" => "row-reverse",
        "reverse-column" => "column-reverse",
        _ => return,
    };
    direction.clear();
    direction.push_str(mapped);
}

/// [`kebabize`] over one map, used before the field split.
fn kebabize_map(fields: &mut JsonMap<String, Json>) {
    let mut holder = Json::Object(std::mem::take(fields));
    kebabize(&mut holder);
    if let Json::Object(restored) = holder {
        *fields = restored;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHAPE: &str = "11111111-1111-1111-1111-111111111111";
    const PAGE: &str = "22222222-2222-2222-2222-222222222222";
    const COLOR: &str = "33333333-3333-3333-3333-333333333333";
    const FILE: &str = "44444444-4444-4444-4444-444444444444";

    fn shape_id() -> Uuid {
        Uuid::parse_str(SHAPE).expect("shape")
    }

    #[test]
    fn decodes_identity_and_keeps_the_rest() {
        let value = serde_json::json!({
            "id": SHAPE,
            "type": "rect",
            "pageId": PAGE,
            "name": "Box",
            "x": 1,
            "y": 2,
            "width": 3,
            "height": 4,
            "fillColorRefId": COLOR
        });
        let shape = ShapeDoc::from_json(&value).expect("shape");

        assert_eq!(shape.id, shape_id());
        assert_eq!(shape.kind, "rect");
        assert_eq!(shape.page_id, Some(Uuid::parse_str(PAGE).expect("page")));
        assert_eq!(shape.fields["name"], Json::String(String::from("Box")));
        assert_eq!(shape.fields["x"], Json::from(1));
        assert_eq!(
            shape.fields["fill-color-ref-id"],
            Json::String(String::from(COLOR))
        );
        assert!(!shape.fields.contains_key("id"));
        assert!(!shape.fields.contains_key("type"));
        assert!(!shape.fields.contains_key("page-id"));
    }

    #[test]
    fn moves_bool_content() {
        let value = serde_json::json!({
            "id": SHAPE,
            "type": "bool",
            "boolContent": ["c1"],
            "content": ["stale"]
        });
        let shape = ShapeDoc::from_json(&value).expect("shape");

        assert_eq!(shape.fields["content"], serde_json::json!(["c1"]));
        assert!(!shape.fields.contains_key("bool-content"));

        let value = serde_json::json!({"id": SHAPE, "type": "bool", "boolContent": ["c1"]});
        let shape = ShapeDoc::from_json(&value).expect("shape");
        assert_eq!(shape.fields["content"], serde_json::json!(["c1"]));
    }

    #[test]
    fn moves_legacy_shadow_color_ids_to_refs() {
        let value = serde_json::json!({
            "id": SHAPE,
            "type": "rect",
            "shadow": [{
                "id": "s1",
                "style": "drop-shadow",
                "color": {
                    "id": COLOR,
                    "fileId": FILE,
                    "color": "#000000",
                    "opacity": 0.5,
                    "extra": "drop"
                }
            }]
        });
        let shape = ShapeDoc::from_json(&value).expect("shape");
        let color = &shape.fields["shadow"][0]["color"];

        assert_eq!(color["ref-id"], Json::String(String::from(COLOR)));
        assert_eq!(color["ref-file"], Json::String(String::from(FILE)));
        assert_eq!(color["color"], Json::String(String::from("#000000")));
        assert_eq!(color["opacity"], serde_json::json!(0.5));
        assert!(color.get("id").is_none());
        assert!(color.get("extra").is_none());
    }

    #[test]
    fn removes_only_invalid_shadow_color_ids() {
        let mut fields = serde_json::json!({
            "shadow": [
                {"color": {"id": COLOR, "color": "#000"}},
                {"color": {"id": "bad", "color": "#000"}}
            ]
        });
        let Json::Object(fields) = &mut fields else {
            unreachable!()
        };
        clean_post_decode(fields);

        assert_eq!(
            fields["shadow"][0]["color"]["id"],
            Json::String(String::from(COLOR))
        );
        assert!(fields["shadow"][1]["color"].get("id").is_none());
    }

    #[test]
    fn rewrites_legacy_flex_directions() {
        for (input, expected) in [
            ("reverse-row", "row-reverse"),
            ("reverse-column", "column-reverse"),
            ("row", "row"),
        ] {
            let value = serde_json::json!({
                "id": SHAPE,
                "type": "frame",
                "layoutFlexDir": input
            });
            let shape = ShapeDoc::from_json(&value).expect("shape");
            assert_eq!(
                shape.fields["layout-flex-dir"],
                Json::String(expected.to_owned())
            );
        }
    }

    #[test]
    fn keeps_camel_case_svg_attrs() {
        let value = serde_json::json!({
            "id": SHAPE,
            "type": "path",
            "svgAttrs": {"strokeWidth": 2, "strokeLinecap": "round"}
        });
        let shape = ShapeDoc::from_json(&value).expect("shape");
        assert_eq!(shape.fields["svg-attrs"]["strokeWidth"], Json::from(2));
    }

    #[test]
    fn rejects_missing_identity() {
        let missing_id = serde_json::json!({"type": "rect"});
        assert_eq!(
            ShapeDoc::from_json(&missing_id),
            Err(DocumentError::Missing("id"))
        );

        let missing_type = serde_json::json!({"id": SHAPE});
        assert_eq!(
            ShapeDoc::from_json(&missing_type),
            Err(DocumentError::Missing("type"))
        );

        let wrong_type = serde_json::json!({"id": SHAPE, "type": 1});
        assert_eq!(
            ShapeDoc::from_json(&wrong_type),
            Err(DocumentError::InvalidType("type"))
        );
    }
}
