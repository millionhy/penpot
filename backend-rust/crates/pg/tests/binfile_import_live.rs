//! Live import transaction for M165.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test binfile_import_live -- --ignored
//! ```

use std::{collections::BTreeMap, time::Duration};

use binfile::{plan_import, plan_write};
use pg::PgBinfileImportStore;
use rpc::commands::binfile::BinfileImportStore;
use sqlx::Row;
use uuid::Uuid;

const TIMESTAMP: i64 = 1_700_000_000_000;

fn database() -> db::Database {
    let url = std::env::var("PENPOT_TEST_DATABASE_URL").expect("PENPOT_TEST_DATABASE_URL");
    let mut options = db::DbOptions::new(url);
    options.max_connections = 2;
    options.min_connections = 0;
    options.acquire_timeout = Duration::from_secs(5);
    db::Database::connect(options).expect("pool")
}

fn uuid(text: &str) -> Uuid {
    Uuid::parse_str(text).expect("uuid")
}

fn sample_write() -> binfile::ImportWritePlan {
    const FILE: &str = "11111111-1111-1111-1111-111111111111";
    const NEW_FILE: &str = "22222222-2222-2222-2222-222222222222";
    const PAGE: &str = "33333333-3333-3333-3333-333333333333";
    const MEDIA: &str = "44444444-4444-4444-4444-444444444444";

    let mut entries = BTreeMap::new();
    entries.insert(
        "manifest.json".to_owned(),
        serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "type": "penpot/export-files",
            "generatedBy": "penpot/2.18.0",
            "referer": "workspace",
            "files": [{"id": FILE, "name": "Manifest Name", "features": ["design-tokens/v1"]}],
            "relations": []
        }))
        .expect("json"),
    );
    entries.insert(
        format!("files/{FILE}.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": FILE,
            "name": "Document Name",
            "revn": 7,
            "vern": 2,
            "version": 67,
            "features": ["design-tokens/v1"],
            "isShared": true,
            "hasMediaTrimmed": false
        }))
        .expect("json"),
    );
    entries.insert(
        format!("files/{FILE}/pages/{PAGE}.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": PAGE,
            "name": "Page",
            "index": 0
        }))
        .expect("json"),
    );
    entries.insert(
        format!("files/{FILE}/media/{MEDIA}.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": MEDIA,
            "mediaId": MEDIA,
            "name": "a.png",
            "width": 4,
            "height": 5,
            "mtype": "image/png"
        }))
        .expect("json"),
    );
    entries.insert(
        format!("objects/{MEDIA}.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": MEDIA,
            "size": 3,
            "contentType": "image/png",
            "bucket": "file-media-object"
        }))
        .expect("json"),
    );
    entries.insert(format!("objects/{MEDIA}.png"), b"png".to_vec());

    let plan = plan_import(&entries).expect("plan");
    let file_ids = [(uuid(FILE), uuid(NEW_FILE))].into_iter().collect();
    let object_ids = [(uuid(MEDIA), uuid(MEDIA))].into_iter().collect();
    plan_write(&entries, &plan, &file_ids, &object_ids, TIMESTAMP, false).expect("write")
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(clippy::too_many_lines, reason = "one live round-trip")]
async fn import_writes_files_data_and_media_in_one_transaction() {
    let database = database();
    let profile = Uuid::new_v4();
    let team = Uuid::new_v4();
    let project = Uuid::new_v4();
    let file = uuid("22222222-2222-2222-2222-222222222222");
    let media = uuid("44444444-4444-4444-4444-444444444444");

    sqlx::query(
        "INSERT INTO profile (id, email, fullname, password, is_active) \
         VALUES ($1, $2, 'Import Owner', '!', true)",
    )
    .bind(profile)
    .bind(format!("rust-import-{profile}@example.com"))
    .execute(database.pool())
    .await
    .expect("insert profile");
    sqlx::query("INSERT INTO team (id, name) VALUES ($1, 'rust-live-import')")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert team");
    sqlx::query("INSERT INTO project (id, team_id, name) VALUES ($1, $2, 'Drafts')")
        .bind(project)
        .bind(team)
        .execute(database.pool())
        .await
        .expect("insert project");
    sqlx::query("INSERT INTO storage_object (id, size, backend) VALUES ($1, 3, 'fs')")
        .bind(media)
        .execute(database.pool())
        .await
        .expect("insert storage object");

    let store = PgBinfileImportStore::new(database.clone());
    let write = sample_write();
    store
        .write_import(&write, profile, project, TIMESTAMP)
        .await
        .expect("import");

    let row = sqlx::query(
        "SELECT f.name, f.revn, f.vern, f.version, f.is_shared, f.features, \
                (extract(epoch FROM f.ignore_sync_until) * 1000)::bigint AS sync_ms, \
                fd.backend, fd.metadata->>'generated-by' AS generated_by, \
                (fd.data IS NOT NULL) AS has_data \
           FROM file AS f JOIN file_data AS fd ON (fd.file_id = f.id) \
          WHERE f.id = $1",
    )
    .bind(file)
    .fetch_one(database.pool())
    .await
    .expect("file row");
    assert_eq!(row.get::<String, _>("name"), "Manifest Name");
    assert_eq!(row.get::<i64, _>("revn"), 7);
    assert_eq!(row.get::<i32, _>("vern"), 2);
    assert_eq!(row.get::<Option<i32>, _>("version"), Some(67));
    assert!(row.get::<bool, _>("is_shared"));
    assert_eq!(
        row.get::<Option<String>, _>("generated_by").as_deref(),
        Some("penpot/2.18.0")
    );
    assert!(row.get::<bool, _>("has_data"));
    assert_eq!(
        row.get::<Option<i64>, _>("sync_ms"),
        Some(TIMESTAMP + 5_000)
    );

    let media_row = sqlx::query(
        "SELECT file_id, is_local, name, width, height, mtype, media_id \
           FROM file_media_object WHERE id = $1",
    )
    .bind(media)
    .fetch_one(database.pool())
    .await
    .expect("media row");
    assert_eq!(media_row.get::<Uuid, _>("file_id"), file);
    assert!(media_row.get::<bool, _>("is_local"));
    assert_eq!(media_row.get::<String, _>("name"), "a.png");
    assert_eq!(media_row.get::<Uuid, _>("media_id"), media);

    let touched: i64 = sqlx::query_scalar(
        "SELECT (extract(epoch FROM modified_at) * 1000)::bigint FROM project WHERE id = $1",
    )
    .bind(project)
    .fetch_one(database.pool())
    .await
    .expect("project touch");
    assert_eq!(touched, TIMESTAMP);

    store
        .write_import(&write, profile, project, TIMESTAMP)
        .await
        .expect_err("duplicate import must fail");

    for sql in [
        "DELETE FROM file_tagged_object_thumbnail WHERE file_id = $1",
        "DELETE FROM file_media_object WHERE file_id = $1",
        "DELETE FROM file_data WHERE file_id = $1",
        "DELETE FROM file WHERE id = $1",
    ] {
        sqlx::query(sql)
            .bind(file)
            .execute(database.pool())
            .await
            .expect("cleanup");
    }
    sqlx::query("DELETE FROM storage_object WHERE id = $1")
        .bind(media)
        .execute(database.pool())
        .await
        .expect("cleanup storage");
    sqlx::query("DELETE FROM project WHERE id = $1")
        .bind(project)
        .execute(database.pool())
        .await
        .expect("cleanup project");
    sqlx::query("DELETE FROM team WHERE id = $1")
        .bind(team)
        .execute(database.pool())
        .await
        .expect("cleanup team");
    sqlx::query("DELETE FROM profile WHERE id = $1")
        .bind(profile)
        .execute(database.pool())
        .await
        .expect("cleanup profile");
}
