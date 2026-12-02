//! Live comment reads and writes for M34.
//!
//! ```text
//! PENPOT_TEST_DATABASE_URL=postgres://penpot:penpot@127.0.0.1:5432/penpot_rust_live \
//!   cargo test -p pg --test comment_live -- --ignored
//! ```

use std::collections::BTreeSet;
use std::time::Duration;

use pg::{PgCommentStore, PgTeamStore};
use rpc::commands::comments::{CommentStore, NewComment, NewThread};
use rpc::commands::teams::TeamStore;
use uuid::Uuid;

fn database() -> db::Database {
    let url = std::env::var("PENPOT_TEST_DATABASE_URL").expect("PENPOT_TEST_DATABASE_URL");
    let mut options = db::DbOptions::new(url);
    options.max_connections = 2;
    options.min_connections = 0;
    options.acquire_timeout = Duration::from_secs(5);
    db::Database::connect(options).expect("pool")
}

#[tokio::test]
#[ignore = "needs disposable PostgreSQL; set PENPOT_TEST_DATABASE_URL"]
#[allow(
    clippy::too_many_lines,
    clippy::float_cmp,
    reason = "one end-to-end comment round trip"
)]
async fn comments_round_trip() {
    let database = database();
    let owner_id = Uuid::new_v4();
    let member_id = Uuid::new_v4();
    let stranger_id = Uuid::new_v4();
    let now_ms = 1_700_000_000_000_i64;
    let later_ms = now_ms + 60_000;

    for (id, label) in [
        (owner_id, "Owner"),
        (member_id, "Member"),
        (stranger_id, "Stranger"),
    ] {
        sqlx::query(
            "INSERT INTO profile (id, email, fullname, password, is_active) \
             VALUES ($1, $2, $3, '!', true)",
        )
        .bind(id)
        .bind(format!("rust-comment-{id}@example.com"))
        .bind(label)
        .execute(database.pool())
        .await
        .expect("insert profile");
    }

    let teams = PgTeamStore::new(database.clone());
    let team = teams
        .create_team(owner_id, "Comments", &[], false, now_ms)
        .await
        .expect("create team");
    sqlx::query(
        "INSERT INTO team_profile_rel (team_id, profile_id, is_owner, is_admin, can_edit) \
         VALUES ($1, $2, false, false, false)",
    )
    .bind(team.id)
    .bind(member_id)
    .execute(database.pool())
    .await
    .expect("insert member");

    let file_id = Uuid::new_v4();
    sqlx::query("INSERT INTO file (id, project_id, name) VALUES ($1, $2, 'Doc')")
        .bind(file_id)
        .bind(team.default_project_id)
        .execute(database.pool())
        .await
        .expect("insert file");

    let store = PgCommentStore::new(database.clone());

    assert!(store
        .file_permissions(owner_id, file_id)
        .await
        .expect("owner permissions")
        .is_some());
    assert!(store
        .file_permissions(member_id, file_id)
        .await
        .expect("member permissions")
        .is_some());
    assert!(store
        .file_permissions(stranger_id, file_id)
        .await
        .expect("stranger permissions")
        .is_none());

    let page_id = Uuid::new_v4();
    let frame_id = Uuid::new_v4();
    let thread_id = Uuid::new_v4();
    let first_comment_id = Uuid::new_v4();
    let thread = store
        .create_thread(NewThread {
            id: thread_id,
            comment_id: first_comment_id,
            file_id,
            owner_id,
            page_id,
            page_name: Some("Page 1"),
            frame_id,
            position: (12.5, 30.0),
            content: "Hello",
            mentions: &[member_id],
            now_ms,
        })
        .await
        .expect("create thread");
    assert_eq!(thread.seqn, 1);
    assert_eq!(thread.page_name.as_deref(), Some("Page 1"));
    assert_eq!(
        thread.participants,
        transit::Value::Set([transit::Value::Uuid(owner_id)].into_iter().collect())
    );
    assert_eq!(thread.comment_id, Some(first_comment_id));

    let seqn: i32 = sqlx::query_scalar("SELECT comment_thread_seqn FROM file WHERE id = $1")
        .bind(file_id)
        .fetch_one(database.pool())
        .await
        .expect("file seqn");
    assert_eq!(seqn, 1);

    let rows = store.threads(owner_id, file_id).await.expect("threads");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, thread_id);
    assert_eq!(rows[0].content, "Hello");
    assert_eq!(rows[0].count_comments, 1);
    assert_eq!(rows[0].count_unread_comments, 1);
    assert_eq!(rows[0].position_x, 12.5);
    assert_eq!(rows[0].position_y, 30.0);
    assert_eq!(rows[0].frame_id, Some(frame_id));

    let users = store
        .comment_users(file_id, member_id)
        .await
        .expect("comment users");
    let ids: BTreeSet<Uuid> = users.iter().map(|user| user.id).collect();
    assert_eq!(ids, BTreeSet::from([member_id, owner_id]));

    let second_comment_id = Uuid::new_v4();
    let comment = store
        .create_comment(NewComment {
            id: second_comment_id,
            thread_id,
            owner_id: member_id,
            page_name: Some("Page 1"),
            content: "Reply",
            mentions: &[owner_id],
            now_ms: later_ms,
        })
        .await
        .expect("create comment");
    assert_eq!(comment.file_id, Some(file_id));
    assert_eq!(comment.owner_fullname.as_deref(), Some("Member"));

    let thread = store
        .thread(member_id, file_id, thread_id)
        .await
        .expect("thread read")
        .expect("thread");
    assert_eq!(thread.count_comments, 2);
    let mentions: BTreeSet<Uuid> = thread.mentions.iter().copied().collect();
    assert_eq!(mentions, BTreeSet::from([owner_id, member_id]));
    let participants = match &thread.participants {
        transit::Value::Set(set) => set
            .iter()
            .filter_map(transit::Value::as_uuid)
            .collect::<BTreeSet<_>>(),
        other => panic!("unexpected participants: {other:?}"),
    };
    assert_eq!(participants, BTreeSet::from([owner_id, member_id]));

    assert!(!store
        .update_comment(
            second_comment_id,
            owner_id,
            "hijack",
            &[],
            Some("Page 1"),
            later_ms
        )
        .await
        .expect("foreign update"));
    assert!(store
        .update_comment(
            second_comment_id,
            member_id,
            "Edited",
            &[owner_id],
            Some("Renamed page"),
            later_ms
        )
        .await
        .expect("own update"));

    store
        .set_thread_resolved(thread_id, true)
        .await
        .expect("resolve");
    store
        .update_thread_position(thread_id, (1.0, 2.0), frame_id, later_ms)
        .await
        .expect("move");
    let thread = store
        .thread(owner_id, file_id, thread_id)
        .await
        .expect("thread read")
        .expect("thread");
    assert!(thread.is_resolved);
    assert_eq!(thread.position_x, 1.0);
    assert_eq!(thread.position_y, 2.0);

    store
        .mark_threads_read(owner_id, &[thread_id], later_ms + 1)
        .await
        .expect("mark read");
    let thread = store
        .thread(owner_id, file_id, thread_id)
        .await
        .expect("thread read")
        .expect("thread");
    assert_eq!(thread.count_unread_comments, 0);

    assert!(!store
        .delete_comment(second_comment_id, owner_id)
        .await
        .expect("foreign delete"));
    assert!(store
        .delete_comment(second_comment_id, member_id)
        .await
        .expect("own delete"));
    assert!(store
        .comments(thread_id)
        .await
        .expect("comments")
        .iter()
        .all(|row| row.id != second_comment_id));

    assert!(!store
        .delete_thread(thread_id, member_id)
        .await
        .expect("foreign thread delete"));
    assert!(store
        .delete_thread(thread_id, owner_id)
        .await
        .expect("thread delete"));
    assert!(store
        .thread_ref(thread_id)
        .await
        .expect("thread ref")
        .is_none());
}
