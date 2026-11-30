//! Profile plugin registry persistence (M98).

use async_trait::async_trait;
use db::Database;
use errors::Cause;
use rpc::commands::plugins::{add_plugin_to_props, remove_plugin_from_props, PluginRegistryStore};
use transit::Value;
use uuid::Uuid;

use crate::profile::decode_props;

/// Locks `profile.props`, applies one registry change and writes it back in
/// the same transaction.
#[derive(Debug, Clone)]
pub struct PgPluginRegistryStore {
    database: Database,
}

impl PgPluginRegistryStore {
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

#[async_trait]
impl PluginRegistryStore for PgPluginRegistryStore {
    async fn add_plugin(
        &self,
        profile_id: Uuid,
        plugin: &Value,
        max_size: usize,
    ) -> Result<Value, Cause> {
        let mut tx = self.database.begin().await?;
        let props = lock_props(&mut tx, profile_id).await?;
        let next = add_plugin_to_props(&props, plugin, max_size)?;
        write_props(&mut tx, profile_id, &next).await?;
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(plugin.clone())
    }

    async fn remove_plugin(
        &self,
        profile_id: Uuid,
        plugin_id: Uuid,
        max_size: usize,
    ) -> Result<bool, Cause> {
        let mut tx = self.database.begin().await?;
        let props = lock_props(&mut tx, profile_id).await?;
        let (next, changed) = remove_plugin_from_props(&props, plugin_id, max_size)?;
        if changed {
            write_props(&mut tx, profile_id, &next).await?;
        }
        tx.commit().await.map_err(db::map_sqlx)?;
        Ok(changed)
    }
}

async fn lock_props(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    profile_id: Uuid,
) -> Result<Value, Cause> {
    let row = sqlx::query(
        "SELECT props::text AS props FROM profile \
          WHERE id = $1 AND deleted_at IS NULL \
          FOR UPDATE",
    )
    .bind(profile_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db::map_sqlx)?;
    let Some(row) = row else {
        return Err(Cause::error(Value::map([
            (Value::kw("type"), Value::kw("not-found")),
            (Value::kw("code"), Value::kw("object-not-found")),
            (Value::kw("hint"), Value::str("not found")),
        ])));
    };
    Ok(decode_props(
        sqlx::Row::try_get(&row, "props").map_err(db::map_sqlx)?,
    ))
}

async fn write_props(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    profile_id: Uuid,
    props: &Value,
) -> Result<(), Cause> {
    sqlx::query("UPDATE profile SET props = $2::text::jsonb WHERE id = $1")
        .bind(profile_id)
        .bind(transit::encode_verbose(props))
        .execute(&mut **tx)
        .await
        .map_err(db::map_sqlx)?;
    Ok(())
}
