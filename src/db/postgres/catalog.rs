//! Permission-scoped PostgreSQL catalog queries.
//!
//! All SQL is fixed at compile time. Browser-supplied identifiers are bound
//! as values, never interpolated as SQL. These queries never inspect row data.
use std::{future::Future, time::Duration};

use sqlx::{PgPool, Row, postgres::PgRow};
use tokio::time::timeout;

use crate::db::{
    adapter::DatabaseAdapter,
    types::{
        Availability, Capability, CatalogList, CatalogObject, CatalogObjectKind, Column,
        ColumnDetail, Constraint, ConstraintKind, DbError, DbErrorKind, Engine, Index, Namespace,
        Overview, PageRequest, PartitionLink, PartitionStorage, Relation, RelationId, RelationKind,
        RelationStats, RowOptions, RowPage, SchemaSize,
    },
};

use super::manager::classify;

/// Explicit caps; the UI displays `truncated` rather than claiming completeness.
const MAX_SCHEMAS: i64 = 300;
const MAX_ADVANCED_OBJECTS: i64 = 500;
const MAX_COLUMNS: i64 = 512;
const MAX_DETAILS: i64 = 300;
const MAX_OVERVIEW: i64 = 20;

#[derive(Clone)]
pub struct PgCatalog {
    pub(super) pool: PgPool,
    pub(super) deadline: Duration,
    pub(super) max_page_size: usize,
    pub(super) cursor_store: std::sync::Arc<std::sync::Mutex<super::row_cursor::CursorStore>>,
}

fn internal(_: sqlx::Error) -> DbError {
    DbError::new(DbErrorKind::Internal)
}
fn get<T>(row: &PgRow, field: &str) -> Result<T, DbError>
where
    T: for<'r> sqlx::Decode<'r, sqlx::Postgres> + sqlx::Type<sqlx::Postgres>,
{
    row.try_get(field).map_err(internal)
}
fn capped<T>(mut items: Vec<T>, limit: i64) -> CatalogList<T> {
    let truncated = items.len() > limit as usize;
    items.truncate(limit as usize);
    CatalogList { items, truncated }
}
fn supported(kind: &str, partition: bool) -> Result<RelationKind, DbError> {
    match (kind, partition) {
        ("r", true) => Ok(RelationKind::Partition),
        ("r", false) => Ok(RelationKind::Table),
        ("p", _) => Ok(RelationKind::PartitionedTable),
        ("v", _) => Ok(RelationKind::View),
        ("m", _) => Ok(RelationKind::MaterializedView),
        ("f", _) => Ok(RelationKind::ForeignTable),
        _ => Err(DbError::new(DbErrorKind::Unsupported)),
    }
}
fn available_bytes(value: Option<i64>) -> Availability<u64> {
    match value.and_then(|n| u64::try_from(n).ok()) {
        Some(value) => Availability::Available(value),
        None => Availability::Unavailable,
    }
}
impl PgCatalog {
    fn user_schema(namespace: &str) -> Result<(), DbError> {
        // System catalogs are intentionally not browser-selectable.
        if namespace.starts_with("pg_") || namespace == "information_schema" {
            return Err(DbError::new(DbErrorKind::InvalidIdentifier));
        }
        Ok(())
    }

    async fn bounded<T, F>(&self, future: F) -> Result<T, DbError>
    where
        F: Future<Output = Result<T, sqlx::Error>>,
    {
        timeout(self.deadline, future)
            .await
            .map_err(|_| DbError::new(DbErrorKind::TimedOut))?
            .map_err(classify)
    }

    /// Resolve a schema-qualified identifier without ever quoting or
    /// interpolating names into SQL. Missing/invisible objects are indistinct.
    pub(super) async fn relation_oid(&self, id: &RelationId) -> Result<i64, DbError> {
        Self::user_schema(&id.namespace)?;
        let row = self
            .bounded(
                sqlx::query(
                    r#"SELECT c.oid::bigint AS oid
                FROM pg_catalog.pg_class c
                JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                WHERE n.nspname = $1 AND c.relname = $2
                  AND c.relkind IN ('r','p','v','m','f')
                  AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                  AND pg_catalog.has_table_privilege(c.oid, 'SELECT')"#,
                )
                .bind(&id.namespace)
                .bind(&id.name)
                .fetch_optional(&self.pool),
            )
            .await?;
        match row {
            Some(row) => get(&row, "oid"),
            None => Err(DbError::new(DbErrorKind::InvalidIdentifier)),
        }
    }

    pub async fn list_schemas(&self) -> Result<CatalogList<Namespace>, DbError> {
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT n.nspname::text AS name
                FROM pg_catalog.pg_namespace n
                WHERE left(n.nspname,3) <> 'pg_'
                  AND n.nspname <> 'information_schema'
                  AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                ORDER BY n.nspname COLLATE "C"
                LIMIT $1"#,
                )
                .bind(MAX_SCHEMAS + 1)
                .fetch_all(&self.pool),
            )
            .await?;
        Ok(capped(
            rows.iter()
                .map(|r| {
                    Ok(Namespace {
                        name: get(r, "name")?,
                    })
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            MAX_SCHEMAS,
        ))
    }

    pub async fn list_relations(&self, namespace: &str) -> Result<CatalogList<Relation>, DbError> {
        Self::user_schema(namespace)?;
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT c.relname::text AS name, c.relkind::text AS kind,
                      c.relispartition AS partition
                FROM pg_catalog.pg_class c
                JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                WHERE n.nspname = $1 AND c.relkind IN ('r','p','v','m','f')
                  AND left(n.nspname,3) <> 'pg_'
                  AND n.nspname <> 'information_schema'
                  AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                  AND pg_catalog.has_table_privilege(c.oid, 'SELECT')
                ORDER BY c.relname COLLATE "C", c.oid"#,
                )
                .bind(namespace)
                .fetch_all(&self.pool),
            )
            .await?;
        Ok(capped(
            rows.iter()
                .map(|r| {
                    let kind: String = get(r, "kind")?;
                    let partition = get(r, "partition")?;
                    Ok(Relation {
                        id: RelationId {
                            namespace: namespace.to_string(),
                            name: get(r, "name")?,
                        },
                        kind: supported(&kind, partition)?,
                    })
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            i64::MAX,
        ))
    }

    pub async fn describe_columns(
        &self,
        id: &RelationId,
    ) -> Result<CatalogList<ColumnDetail>, DbError> {
        let oid = self.relation_oid(id).await?;
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT a.attnum::int2 AS position, a.attname::text AS name,
                      pg_catalog.format_type(a.atttypid, a.atttypmod) AS native_type,
                      NOT a.attnotnull AS nullable,
                      pg_catalog.pg_get_expr(def.adbin, def.adrelid) AS default_expression,
                      EXISTS (SELECT 1 FROM pg_catalog.pg_constraint con
                              WHERE con.conrelid = a.attrelid AND con.contype='p'
                                AND a.attnum = ANY(con.conkey)) AS primary_key,
                      EXISTS (SELECT 1 FROM pg_catalog.pg_constraint con
                              WHERE con.conrelid = a.attrelid AND con.contype='u'
                                AND a.attnum = ANY(con.conkey)) AS unique_key,
                      CASE a.attidentity::text WHEN 'a' THEN 'ALWAYS' WHEN 'd' THEN 'BY DEFAULT' ELSE NULL END AS identity,
                      CASE a.attgenerated::text WHEN 's' THEN 'STORED' WHEN 'v' THEN 'VIRTUAL' ELSE NULL END AS generated,
                      CASE WHEN ty.typtype='d' THEN
                          pg_catalog.format_type(ty.oid, NULL) ELSE NULL END AS domain,
                      CASE WHEN ty.typtype='e' THEN ARRAY(
                        SELECT e.enumlabel::text FROM pg_catalog.pg_enum e
                        WHERE e.enumtypid=ty.oid ORDER BY e.enumsortorder
                      ) ELSE NULL END AS enum_values,
                      pg_catalog.col_description(a.attrelid, a.attnum) AS comment
                FROM pg_catalog.pg_attribute a
                JOIN pg_catalog.pg_type ty ON ty.oid=a.atttypid
                LEFT JOIN pg_catalog.pg_attrdef def
                     ON def.adrelid=a.attrelid AND def.adnum=a.attnum
                WHERE a.attrelid::bigint=$1 AND a.attnum>0 AND NOT a.attisdropped
                ORDER BY a.attnum LIMIT $2"#,
                )
                .bind(oid)
                .bind(MAX_COLUMNS + 1)
                .fetch_all(&self.pool),
            )
            .await?;
        Ok(capped(
            rows.iter()
                .map(|r| {
                    let enum_values: Option<Vec<String>> = get(r, "enum_values")?;
                    Ok(ColumnDetail {
                        column: Column {
                            name: get(r, "name")?,
                            native_type: get(r, "native_type")?,
                            nullable: get(r, "nullable")?,
                            primary_key: get(r, "primary_key")?,
                            default_expression: get(r, "default_expression")?,
                        },
                        position: get(r, "position")?,
                        unique_key: get(r, "unique_key")?,
                        identity: get(r, "identity")?,
                        generated: get(r, "generated")?,
                        domain: get(r, "domain")?,
                        enum_values: enum_values
                            .map_or(Availability::Unavailable, Availability::Available),
                        comment: get(r, "comment")?,
                    })
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            MAX_COLUMNS,
        ))
    }

    /// Databases the role may connect to (templates and disallowed ones are hidden).
    pub async fn connectable_databases(&self) -> Result<Vec<String>, DbError> {
        let rows = self
            .bounded(
                sqlx::query(
                    "SELECT datname::text AS name FROM pg_catalog.pg_database \
                     WHERE datallowconn AND NOT datistemplate \
                       AND pg_catalog.has_database_privilege(datname, 'CONNECT') \
                     ORDER BY datname LIMIT 201",
                )
                .fetch_all(&self.pool),
            )
            .await?;
        rows.iter().take(200).map(|r| get(r, "name")).collect()
    }

    pub async fn connectable_database_sizes(&self) -> Result<Vec<(String, u64)>, DbError> {
        let rows = self
            .bounded(
                sqlx::query(
                    "SELECT datname::text AS name, pg_catalog.pg_database_size(datname)::bigint AS bytes \
                     FROM pg_catalog.pg_database WHERE datallowconn AND NOT datistemplate \
                       AND pg_catalog.has_database_privilege(datname, 'CONNECT') \
                     ORDER BY datname LIMIT 201",
                )
                .fetch_all(&self.pool),
            )
            .await?;
        rows.iter()
            .take(200)
            .map(|row| Ok((get(row, "name")?, get::<i64>(row, "bytes")?.max(0) as u64)))
            .collect()
    }

    /// Estimated rows (`reltuples`) and total size of each table in a schema.
    pub async fn table_sizes(
        &self,
        namespace: &str,
    ) -> Result<Vec<crate::db::types::RelationSize>, DbError> {
        Self::user_schema(namespace)?;
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT c.relname::text AS name,
                              CASE WHEN c.reltuples < 0 THEN NULL ELSE c.reltuples::bigint END AS rows,
                              CASE WHEN c.relkind IN ('r','m') THEN pg_catalog.pg_total_relation_size(c.oid) END AS bytes
                       FROM pg_catalog.pg_class c
                       JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
                       WHERE n.nspname = $1 AND c.relkind IN ('r','p','m')
                         AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                         AND pg_catalog.has_table_privilege(c.oid, 'SELECT')
                       ORDER BY c.relname"#,
                )
                .bind(namespace)
                .fetch_all(&self.pool),
            )
            .await?;
        rows.iter()
            .map(|r| {
                let rows: Option<i64> = get(r, "rows")?;
                let bytes: Option<i64> = get(r, "bytes")?;
                Ok(crate::db::types::RelationSize {
                    name: get(r, "name")?,
                    rows,
                    bytes: bytes.and_then(|b| u64::try_from(b).ok()),
                })
            })
            .collect()
    }

    /// Visible table count and estimated size per schema.
    pub async fn schema_totals(&self) -> Result<Vec<crate::db::types::SchemaSummary>, DbError> {
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT n.nspname::text AS name,
                              count(*) FILTER (WHERE c.relkind IN ('r','p','f') AND NOT c.relispartition
                                  AND pg_catalog.has_table_privilege(c.oid,'SELECT'))::int AS tables,
                              COALESCE(sum(pg_catalog.pg_total_relation_size(c.oid))
                                  FILTER (WHERE c.relkind IN ('r','m')
                                  AND pg_catalog.has_table_privilege(c.oid,'SELECT')), 0)::bigint AS bytes
                       FROM pg_catalog.pg_namespace n
                       LEFT JOIN pg_catalog.pg_class c ON c.relnamespace = n.oid
                       WHERE left(n.nspname, 3) <> 'pg_' AND n.nspname <> 'information_schema'
                         AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                       GROUP BY n.nspname ORDER BY n.nspname LIMIT 201"#,
                )
                .fetch_all(&self.pool),
            )
            .await?;
        rows.iter()
            .take(200)
            .map(|r| {
                let tables: i32 = get(r, "tables")?;
                let bytes: i64 = get(r, "bytes")?;
                Ok(crate::db::types::SchemaSummary {
                    name: get(r, "name")?,
                    tables: u32::try_from(tables).unwrap_or(0),
                    bytes: u64::try_from(bytes).ok(),
                })
            })
            .collect()
    }

    /// Full text of one cell addressed by the whole primary key. Identifiers are checked
    /// against the catalog and quoted; the key values are bound, never interpolated.
    pub async fn cell_text(
        &self,
        id: &RelationId,
        column: &str,
        key: &[(String, String)],
    ) -> Result<crate::db::types::CellValue, DbError> {
        use super::row_query::quote;
        let columns = self.describe_columns(id).await?.items;
        let key_columns = key.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
        if key.is_empty()
            || !self.is_unique_key(id, &key_columns).await?
            || !columns.iter().any(|c| c.column.name == column)
        {
            return Err(DbError::new(DbErrorKind::InvalidIdentifier));
        }
        let mut sql = format!(
            "SELECT left({}::text, {}) AS v FROM {}.{} WHERE ",
            quote(column)?,
            crate::db::types::MAX_CELL_CHARS + 1,
            quote(&id.namespace)?,
            quote(&id.name)?
        );
        for (index, (name, _)) in key.iter().enumerate() {
            if index > 0 {
                sql.push_str(" AND ");
            }
            sql.push_str(&format!("{}::text = ${}", quote(name)?, index + 1));
        }
        sql.push_str(" LIMIT 1");
        let mut query = sqlx::query(&sql);
        for (_, value) in key {
            query = query.bind(value);
        }
        let row = self.bounded(query.fetch_optional(&self.pool)).await?;
        let text: Option<String> = match row {
            Some(row) => get(&row, "v")?,
            None => return Err(DbError::new(DbErrorKind::InvalidIdentifier)),
        };
        Ok(finish_cell(text))
    }

    pub async fn list_constraints(
        &self,
        id: &RelationId,
    ) -> Result<CatalogList<Constraint>, DbError> {
        let oid = self.relation_oid(id).await?;
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT con.conname::text AS name, con.contype::text AS kind,
                      pg_catalog.pg_get_constraintdef(con.oid, true) AS definition,
                      ARRAY(SELECT a.attname::text
                            FROM unnest(con.conkey) WITH ORDINALITY AS k(attnum, pos)
                            JOIN pg_catalog.pg_attribute a
                              ON a.attrelid=con.conrelid AND a.attnum=k.attnum
                            ORDER BY k.pos) AS columns,
                      CASE WHEN target.oid IS NOT NULL
                         AND pg_catalog.has_schema_privilege(tns.oid,'USAGE')
                         AND pg_catalog.has_table_privilege(target.oid,'SELECT')
                         THEN tns.nspname::text ELSE NULL END AS target_schema,
                      CASE WHEN target.oid IS NOT NULL
                         AND pg_catalog.has_schema_privilege(tns.oid,'USAGE')
                         AND pg_catalog.has_table_privilege(target.oid,'SELECT')
                         THEN target.relname::text ELSE NULL END AS target_name,
                      CASE WHEN target.oid IS NOT NULL
                         AND pg_catalog.has_schema_privilege(tns.oid,'USAGE')
                         AND pg_catalog.has_table_privilege(target.oid,'SELECT')
                         THEN ARRAY(SELECT a.attname::text
                                    FROM unnest(con.confkey) WITH ORDINALITY AS k(attnum,pos)
                                    JOIN pg_catalog.pg_attribute a
                                      ON a.attrelid=con.confrelid AND a.attnum=k.attnum
                                    ORDER BY k.pos)
                         ELSE ARRAY[]::text[] END AS target_columns
                FROM pg_catalog.pg_constraint con
                LEFT JOIN pg_catalog.pg_class target ON target.oid=con.confrelid
                LEFT JOIN pg_catalog.pg_namespace tns ON tns.oid=target.relnamespace
                WHERE con.conrelid::bigint=$1
                  AND con.contype IN ('p','u','f','c','x')
                ORDER BY con.conname COLLATE "C" LIMIT $2"#,
                )
                .bind(oid)
                .bind(MAX_DETAILS + 1)
                .fetch_all(&self.pool),
            )
            .await?;
        Ok(capped(
            rows.iter()
                .map(|r| {
                    let kind: String = get(r, "kind")?;
                    let kind = match kind.as_str() {
                        "p" => ConstraintKind::Primary,
                        "u" => ConstraintKind::Unique,
                        "f" => ConstraintKind::ForeignKey,
                        "c" => ConstraintKind::Check,
                        "x" => ConstraintKind::Exclusion,
                        _ => return Err(DbError::new(DbErrorKind::Unsupported)),
                    };
                    let target_schema: Option<String> = get(r, "target_schema")?;
                    let target_name: Option<String> = get(r, "target_name")?;
                    let target_visible = target_schema.is_some() && target_name.is_some();
                    // pg_get_constraintdef can include an otherwise inaccessible
                    // referenced table name. Do not render that raw definition.
                    let definition = if kind == ConstraintKind::ForeignKey && !target_visible {
                        "Foreign key references a relation not visible to this role".to_string()
                    } else {
                        get(r, "definition")?
                    };
                    Ok(Constraint {
                        name: get(r, "name")?,
                        kind,
                        columns: get(r, "columns")?,
                        references: target_schema
                            .zip(target_name)
                            .map(|(namespace, name)| RelationId { namespace, name }),
                        referenced_columns: get(r, "target_columns")?,
                        definition,
                    })
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            MAX_DETAILS,
        ))
    }

    pub async fn list_indexes(&self, id: &RelationId) -> Result<CatalogList<Index>, DbError> {
        let oid = self.relation_oid(id).await?;
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT idx.relname::text AS name, i.indisunique AS unique_flag,
                      i.indisprimary AS primary_flag, i.indisvalid AS valid,
                      pg_catalog.pg_get_indexdef(i.indexrelid) AS definition,
                      pg_catalog.pg_get_expr(i.indpred, i.indrelid) AS predicate,
                      ARRAY(SELECT pg_catalog.pg_get_indexdef(i.indexrelid,k.pos,true)
                            FROM generate_series(1,i.indnkeyatts::int) AS k(pos)
                            ORDER BY k.pos) AS columns
                FROM pg_catalog.pg_index i
                JOIN pg_catalog.pg_class idx ON idx.oid=i.indexrelid
                WHERE i.indrelid::bigint=$1
                ORDER BY idx.relname COLLATE "C" LIMIT $2"#,
                )
                .bind(oid)
                .bind(MAX_DETAILS + 1)
                .fetch_all(&self.pool),
            )
            .await?;
        Ok(capped(
            rows.iter()
                .map(|r| {
                    Ok(Index {
                        name: get(r, "name")?,
                        unique: get(r, "unique_flag")?,
                        primary: get(r, "primary_flag")?,
                        valid: get(r, "valid")?,
                        predicate: get(r, "predicate")?,
                        definition: get(r, "definition")?,
                        columns_or_expressions: get(r, "columns")?,
                    })
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            MAX_DETAILS,
        ))
    }

    pub async fn list_partitions(
        &self,
        id: &RelationId,
    ) -> Result<CatalogList<PartitionLink>, DbError> {
        let oid = self.relation_oid(id).await?;
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT pn.nspname::text AS parent_schema, p.relname::text AS parent_name,
                      cn.nspname::text AS child_schema, c.relname::text AS child_name,
                      pg_catalog.pg_get_expr(c.relpartbound,c.oid,true) AS bound
                FROM pg_catalog.pg_inherits inh
                JOIN pg_catalog.pg_class p ON p.oid=inh.inhparent
                JOIN pg_catalog.pg_namespace pn ON pn.oid=p.relnamespace
                JOIN pg_catalog.pg_class c ON c.oid=inh.inhrelid
                JOIN pg_catalog.pg_namespace cn ON cn.oid=c.relnamespace
                WHERE (inh.inhparent::bigint=$1 OR inh.inhrelid::bigint=$1)
                  AND c.relispartition
                  AND pg_catalog.has_schema_privilege(pn.oid,'USAGE')
                  AND pg_catalog.has_schema_privilege(cn.oid,'USAGE')
                  AND pg_catalog.has_table_privilege(p.oid,'SELECT')
                  AND pg_catalog.has_table_privilege(c.oid,'SELECT')
                ORDER BY pn.nspname, p.relname, cn.nspname, c.relname LIMIT $2"#,
                )
                .bind(oid)
                .bind(MAX_DETAILS + 1)
                .fetch_all(&self.pool),
            )
            .await?;
        Ok(capped(
            rows.iter()
                .map(|r| {
                    Ok(PartitionLink {
                        parent: RelationId {
                            namespace: get(r, "parent_schema")?,
                            name: get(r, "parent_name")?,
                        },
                        child: RelationId {
                            namespace: get(r, "child_schema")?,
                            name: get(r, "child_name")?,
                        },
                        bound: get(r, "bound")?,
                    })
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            MAX_DETAILS,
        ))
    }

    pub async fn relation_statistics(&self, id: &RelationId) -> Result<RelationStats, DbError> {
        let oid = self.relation_oid(id).await?;
        let row = self
            .bounded(
                sqlx::query(
                    r#"SELECT c.relkind::text AS relation_kind,
                      CASE WHEN c.relkind IN ('r','m') AND c.reltuples>=0
                         THEN c.reltuples::bigint ELSE NULL END AS rows_estimate,
                      CASE WHEN c.relkind IN ('r','m')
                         THEN pg_catalog.pg_table_size(c.oid) ELSE NULL END AS table_bytes,
                      CASE WHEN c.relkind IN ('r','m')
                         THEN pg_catalog.pg_indexes_size(c.oid) ELSE NULL END AS index_bytes,
                      CASE WHEN c.relkind IN ('r','m')
                         THEN pg_catalog.pg_total_relation_size(c.oid)
                         ELSE NULL END AS total_bytes
                FROM pg_catalog.pg_class c WHERE c.oid::bigint=$1"#,
                )
                .bind(oid)
                .fetch_one(&self.pool),
            )
            .await?;
        let estimate: Option<i64> = get(&row, "rows_estimate")?;
        let kind: String = get(&row, "relation_kind")?;
        Ok(RelationStats {
            relation_kind: Availability::Available(match kind.as_str() {
                "r" => RelationKind::Table,
                "p" => RelationKind::PartitionedTable,
                "v" => RelationKind::View,
                "m" => RelationKind::MaterializedView,
                "f" => RelationKind::ForeignTable,
                _ => return Err(DbError::new(DbErrorKind::Unsupported)),
            }),
            estimated_rows: estimate.map_or(Availability::Unavailable, Availability::Available),
            table_bytes: available_bytes(get(&row, "table_bytes")?),
            index_bytes: available_bytes(get(&row, "index_bytes")?),
            total_bytes: available_bytes(get(&row, "total_bytes")?),
        })
    }

    /// Return the trusted namespace for PostGIS functions, if the extension is
    /// installed in this database. The namespace is quoted before SQL use.
    pub async fn postgis_schema(&self) -> Result<Option<String>, DbError> {
        self.bounded(
            sqlx::query_scalar::<_, String>(
                r#"SELECT n.nspname::text
                   FROM pg_catalog.pg_extension e
                   JOIN pg_catalog.pg_namespace n ON n.oid=e.extnamespace
                   WHERE e.extname='postgis' LIMIT 1"#,
            )
            .fetch_optional(&self.pool),
        )
        .await
    }

    /// Metadata only. Never invoke routines or read sequence values.
    pub async fn list_advanced(
        &self,
        namespace: &str,
    ) -> Result<CatalogList<CatalogObject>, DbError> {
        self.catalog_objects(namespace, true, None).await
    }

    async fn catalog_objects(
        &self,
        namespace: &str,
        definitions: bool,
        target: Option<(CatalogObjectKind, &str)>,
    ) -> Result<CatalogList<CatalogObject>, DbError> {
        Self::user_schema(namespace)?;
        // Select at most 501 visible object OIDs before decompiling
        // procedure/trigger bodies. This bounds expensive source retrieval
        // even when PostGIS installs thousands of public functions.
        let rows = self
            .bounded(
                sqlx::query(
                    r#"WITH visible AS (
                SELECT CASE p.prokind WHEN 'p' THEN 'procedure'
                       ELSE 'function' END::text AS kind,
                       n.nspname::text AS namespace,
                       (p.proname || '(' ||
                        pg_catalog.pg_get_function_identity_arguments(p.oid) || ')')::text AS name,
                       p.oid AS object_oid
                FROM pg_catalog.pg_proc p
                JOIN pg_catalog.pg_namespace n ON n.oid=p.pronamespace
                WHERE n.nspname=$1 AND p.prokind IN ('f','p')
                  AND pg_catalog.has_schema_privilege(n.oid,'USAGE')
                  AND pg_catalog.has_function_privilege(p.oid,'EXECUTE')
                UNION ALL
                SELECT 'sequence', n.nspname::text, c.relname::text, c.oid
                FROM pg_catalog.pg_class c
                JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
                WHERE n.nspname=$1 AND c.relkind='S'
                  AND pg_catalog.has_schema_privilege(n.oid,'USAGE')
                  AND (pg_catalog.has_sequence_privilege(c.oid,'SELECT')
                       OR pg_catalog.has_sequence_privilege(c.oid,'USAGE'))
                UNION ALL
                SELECT 'type', n.nspname::text, t.typname::text, t.oid
                FROM pg_catalog.pg_type t
                JOIN pg_catalog.pg_namespace n ON n.oid=t.typnamespace
                WHERE n.nspname=$1 AND t.typtype IN ('e','d','c')
                  AND (t.typtype <> 'c' OR EXISTS (
                       SELECT 1 FROM pg_catalog.pg_class c
                       WHERE c.oid=t.typrelid AND c.relkind='c'))
                  AND pg_catalog.has_schema_privilege(n.oid,'USAGE')
                  AND pg_catalog.has_type_privilege(t.oid,'USAGE')
                UNION ALL
                SELECT 'trigger', n.nspname::text,
                       (c.relname || '.' || tr.tgname)::text, tr.oid
                FROM pg_catalog.pg_trigger tr
                JOIN pg_catalog.pg_class c ON c.oid=tr.tgrelid
                JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
                WHERE n.nspname=$1 AND NOT tr.tgisinternal
                  AND pg_catalog.has_schema_privilege(n.oid,'USAGE')
                  AND pg_catalog.has_table_privilege(c.oid,'SELECT')
            )
            SELECT chosen.kind, chosen.namespace, chosen.name,
                   CASE WHEN $3 THEN left(CASE chosen.kind
                        WHEN 'function' THEN pg_catalog.pg_get_functiondef(chosen.object_oid)
                        WHEN 'procedure' THEN pg_catalog.pg_get_functiondef(chosen.object_oid)
                        WHEN 'trigger' THEN pg_catalog.pg_get_triggerdef(chosen.object_oid,true)
                        WHEN 'sequence' THEN (
                            SELECT pg_catalog.format('AS %s START %s INCREMENT %s MINVALUE %s MAXVALUE %s CACHE %s %s',
                                pg_catalog.format_type(s.seqtypid, NULL), s.seqstart, s.seqincrement,
                                s.seqmin, s.seqmax, s.seqcache,
                                CASE WHEN s.seqcycle THEN 'CYCLE' ELSE 'NO CYCLE' END)
                            FROM pg_catalog.pg_sequence s WHERE s.seqrelid=chosen.object_oid
                        )
                        WHEN 'type' THEN (
                            SELECT CASE t.typtype
                                WHEN 'e' THEN pg_catalog.format('ENUM (%s)', (
                                    SELECT pg_catalog.string_agg(pg_catalog.quote_literal(e.enumlabel), ', ' ORDER BY e.enumsortorder)
                                    FROM (
                                        SELECT enumlabel, enumsortorder FROM pg_catalog.pg_enum
                                        WHERE enumtypid=t.oid ORDER BY enumsortorder LIMIT 512
                                    ) e
                                ))
                                WHEN 'd' THEN pg_catalog.format('DOMAIN AS %s%s%s',
                                    pg_catalog.format_type(t.typbasetype, t.typtypmod),
                                    COALESCE(' DEFAULT ' || t.typdefault, ''),
                                    CASE WHEN t.typnotnull THEN ' NOT NULL' ELSE '' END)
                                WHEN 'c' THEN pg_catalog.format('COMPOSITE (%s)', (
                                    SELECT pg_catalog.string_agg(pg_catalog.format('%I %s',
                                        a.attname, pg_catalog.format_type(a.atttypid,a.atttypmod)), ', ' ORDER BY a.attnum)
                                    FROM pg_catalog.pg_attribute a
                                    WHERE a.attrelid=t.typrelid AND a.attnum>0 AND NOT a.attisdropped
                                ))
                            END
                            FROM pg_catalog.pg_type t WHERE t.oid=chosen.object_oid
                        )
                   END, 4096) END::text AS definition
            FROM (
                SELECT kind,namespace,name,object_oid FROM visible
                WHERE ($4::text IS NULL OR kind=$4) AND ($5::text IS NULL OR name=$5)
                ORDER BY kind,name COLLATE "C" LIMIT $2
            ) chosen
            ORDER BY chosen.kind,chosen.name COLLATE "C""#,
                )
                .bind(namespace)
                .bind(if target.is_some() { 1 } else { MAX_ADVANCED_OBJECTS + 1 })
                .bind(definitions)
                .bind(target.map(|(kind, _)| kind.code()))
                .bind(target.map(|(_, name)| name))
                .fetch_all(&self.pool),
            )
            .await?;
        Ok(capped(
            rows.iter()
                .map(|r| {
                    let kind: String = get(r, "kind")?;
                    let kind = match kind.as_str() {
                        "function" => CatalogObjectKind::Function,
                        "procedure" => CatalogObjectKind::Procedure,
                        "sequence" => CatalogObjectKind::Sequence,
                        "type" => CatalogObjectKind::UserType,
                        "trigger" => CatalogObjectKind::Trigger,
                        _ => return Err(DbError::new(DbErrorKind::Unsupported)),
                    };
                    let def: Option<String> = get(r, "definition")?;
                    Ok(CatalogObject {
                        kind,
                        namespace: get(r, "namespace")?,
                        name: get(r, "name")?,
                        definition: def.map_or(Availability::Unavailable, Availability::Available),
                    })
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            MAX_ADVANCED_OBJECTS,
        ))
    }

    /// Estimated overview sizes (relpages * block_size). No table-wide scans.
    pub async fn advanced_overview(&self) -> Result<Overview, DbError> {
        let schemas = self.list_schemas().await?;
        let extensions = self.bounded(sqlx::query(
            "SELECT extname::text AS name FROM pg_catalog.pg_extension ORDER BY extname LIMIT 65"
        ).fetch_all(&self.pool)).await?
            .iter().take(64).map(|r| get(r,"name"))
            .collect::<Result<Vec<String>,DbError>>()?;
        let largest = self
            .bounded(
                sqlx::query(
                    r#"SELECT n.nspname::text AS namespace, c.relname::text AS name,
                      GREATEST(c.relpages::bigint,0)
                        * pg_catalog.current_setting('block_size')::bigint AS bytes_estimate
                FROM pg_catalog.pg_class c
                JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
                WHERE c.relkind IN ('r','m')
                  AND left(n.nspname,3) <> 'pg_'
                  AND n.nspname<>'information_schema'
                  AND pg_catalog.has_schema_privilege(n.oid,'USAGE')
                  AND pg_catalog.has_table_privilege(c.oid,'SELECT')
                ORDER BY bytes_estimate DESC, n.nspname, c.relname
                LIMIT $1"#,
                )
                .bind(MAX_OVERVIEW + 1)
                .fetch_all(&self.pool),
            )
            .await?;
        let largest = capped(
            largest
                .iter()
                .map(|r| {
                    Ok((
                        RelationId {
                            namespace: get(r, "namespace")?,
                            name: get(r, "name")?,
                        },
                        available_bytes(get(r, "bytes_estimate")?),
                    ))
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            MAX_OVERVIEW,
        );
        let sizes = self.bounded(sqlx::query(
            r#"SELECT n.nspname::text AS namespace,
                      SUM(GREATEST(c.relpages::bigint,0)
                          * pg_catalog.current_setting('block_size')::bigint)::bigint AS bytes_estimate
                FROM pg_catalog.pg_class c
                JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
                WHERE c.relkind IN ('r','m')
                  AND left(n.nspname,3) <> 'pg_'
                  AND n.nspname<>'information_schema'
                  AND pg_catalog.has_schema_privilege(n.oid,'USAGE')
                  AND pg_catalog.has_table_privilege(c.oid,'SELECT')
                GROUP BY n.nspname
                ORDER BY bytes_estimate DESC, n.nspname LIMIT $1"#
        ).bind(MAX_SCHEMAS+1).fetch_all(&self.pool)).await?;
        let sizes = capped(
            sizes
                .iter()
                .map(|r| {
                    Ok(SchemaSize {
                        namespace: get(r, "namespace")?,
                        estimated_bytes: available_bytes(get(r, "bytes_estimate")?),
                    })
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            MAX_SCHEMAS,
        );
        // One bounded catalog count, never an N+1 query per schema.
        let visible = self
            .bounded(
                sqlx::query(
                    r#"SELECT c.oid::bigint AS oid
                FROM pg_catalog.pg_class c
                JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
                WHERE c.relkind IN ('r','p','v','m','f')
                  AND left(n.nspname,3) <> 'pg_'
                  AND n.nspname <> 'information_schema'
                  AND pg_catalog.has_schema_privilege(n.oid,'USAGE')
                  AND pg_catalog.has_table_privilege(c.oid,'SELECT')
                LIMIT 5001"#,
                )
                .fetch_all(&self.pool),
            )
            .await?;
        let visible_relation_count = visible.len().min(5000);
        let truncated = schemas.truncated
            || sizes.truncated
            || largest.truncated
            || visible.len() > 5000
            || extensions.len() == 64;
        Ok(Overview {
            extensions,
            schema_sizes: sizes,
            largest_relations: largest,
            visible_relation_count,
            visible_schema_count: schemas.items.len(),
            truncated,
        })
    }
}

// RPITIT: consumers of the engine-neutral interface never access pg_catalog SQL.
#[async_trait::async_trait]
impl DatabaseAdapter for PgCatalog {
    fn engine(&self) -> Engine {
        Engine::PostgreSql
    }
    async fn cell_value(
        &self,
        relation: &RelationId,
        column: &str,
        key: &[(String, String)],
    ) -> Result<crate::db::types::CellValue, DbError> {
        self.cell_text(relation, column, key).await
    }
    async fn is_unique_key(
        &self,
        relation: &RelationId,
        columns: &[String],
    ) -> Result<bool, DbError> {
        let indexes = self.list_indexes(relation).await?;
        Ok(indexes
            .items
            .into_iter()
            .any(|index| index.unique && index.columns_or_expressions == columns))
    }
    async fn relation_sizes(
        &self,
        namespace: &str,
    ) -> Result<Vec<crate::db::types::RelationSize>, DbError> {
        self.table_sizes(namespace).await
    }
    async fn list_databases(&self) -> Result<Vec<String>, DbError> {
        self.connectable_databases().await
    }
    async fn database_sizes(&self) -> Result<Vec<(String, u64)>, DbError> {
        self.connectable_database_sizes().await
    }
    async fn schema_summaries(&self) -> Result<Vec<crate::db::types::SchemaSummary>, DbError> {
        self.schema_totals().await
    }

    fn sort_supported(&self, native_type: &str) -> bool {
        super::row_query::sort_supported(native_type)
    }
    fn supports(&self, capability: Capability) -> bool {
        matches!(
            capability,
            Capability::Schemas
                | Capability::Views
                | Capability::MaterializedViews
                | Capability::Indexes
                | Capability::ForeignKeys
                | Capability::EstimatedRows
                | Capability::StorageSizes
                | Capability::SpatialTypes
                | Capability::Routines
                | Capability::Sequences
                | Capability::UserTypes
                | Capability::Triggers
                | Capability::PartitionHierarchy
        )
    }
    async fn namespaces(&self) -> Result<Vec<Namespace>, DbError> {
        Ok(self.list_schemas().await?.items)
    }
    async fn relations(&self, namespace: &str) -> Result<Vec<Relation>, DbError> {
        Ok(self.list_relations(namespace).await?.items)
    }
    async fn columns(&self, id: &RelationId) -> Result<Vec<Column>, DbError> {
        Ok(self
            .describe_columns(id)
            .await?
            .items
            .into_iter()
            .map(|d| d.column)
            .collect())
    }
    async fn statistics(&self, id: &RelationId) -> Result<RelationStats, DbError> {
        self.relation_statistics(id).await
    }
    async fn column_details(&self, id: &RelationId) -> Result<CatalogList<ColumnDetail>, DbError> {
        self.describe_columns(id).await
    }
    async fn constraints(&self, id: &RelationId) -> Result<CatalogList<Constraint>, DbError> {
        self.list_constraints(id).await
    }
    async fn indexes(&self, id: &RelationId) -> Result<CatalogList<Index>, DbError> {
        self.list_indexes(id).await
    }
    async fn partitions(&self, id: &RelationId) -> Result<CatalogList<PartitionLink>, DbError> {
        self.list_partitions(id).await
    }
    async fn advanced_objects(
        &self,
        namespace: &str,
    ) -> Result<CatalogList<CatalogObject>, DbError> {
        self.list_advanced(namespace).await
    }
    async fn overview(&self) -> Result<Overview, DbError> {
        self.advanced_overview().await
    }
    async fn page(
        &self,
        id: &RelationId,
        opts: crate::db::types::RowOptions,
    ) -> Result<RowPage, DbError> {
        self.fetch_rows(id, opts).await
    }
    async fn rows(&self, id: &RelationId, opts: PageRequest) -> Result<RowPage, DbError> {
        self.offset_page(id, opts).await
    }
    async fn list_schemas(&self) -> Result<CatalogList<Namespace>, DbError> {
        PgCatalog::list_schemas(self).await
    }
    async fn list_relations(&self, namespace: &str) -> Result<CatalogList<Relation>, DbError> {
        PgCatalog::list_relations(self, namespace).await
    }
    async fn describe_columns(
        &self,
        id: &RelationId,
    ) -> Result<CatalogList<ColumnDetail>, DbError> {
        PgCatalog::describe_columns(self, id).await
    }
    async fn list_constraints(&self, id: &RelationId) -> Result<CatalogList<Constraint>, DbError> {
        PgCatalog::list_constraints(self, id).await
    }
    async fn list_indexes(&self, id: &RelationId) -> Result<CatalogList<Index>, DbError> {
        PgCatalog::list_indexes(self, id).await
    }
    async fn list_partitions(
        &self,
        id: &RelationId,
    ) -> Result<CatalogList<PartitionLink>, DbError> {
        PgCatalog::list_partitions(self, id).await
    }
    async fn exact_row_count(&self, id: &RelationId) -> Result<u64, DbError> {
        let stats = self.relation_statistics(id).await?;
        if !matches!(
            stats.relation_kind,
            Availability::Available(
                RelationKind::Table
                    | RelationKind::PartitionedTable
                    | RelationKind::MaterializedView
            )
        ) {
            return Err(DbError::new(DbErrorKind::Unsupported));
        }
        let namespace = super::row_query::quote(&id.namespace)?;
        let name = super::row_query::quote(&id.name)?;
        let sql = format!("SELECT pg_catalog.count(*) FROM {namespace}.{name}");
        let count: i64 = self
            .bounded(sqlx::query_scalar(&sql).fetch_one(&self.pool))
            .await?;
        u64::try_from(count).map_err(|_| DbError::new(DbErrorKind::Internal))
    }

    async fn partition_storage(
        &self,
        id: &RelationId,
    ) -> Result<Option<PartitionStorage>, DbError> {
        let oid = self.relation_oid(id).await?;
        let totals = self.bounded(
            sqlx::query(
                r#"SELECT COALESCE(sum(pg_catalog.pg_table_size(oid)), 0)::bigint AS table_bytes,
                          COALESCE(sum(pg_catalog.pg_indexes_size(oid)), 0)::bigint AS index_bytes,
                          COALESCE(sum(pg_catalog.pg_total_relation_size(oid)), 0)::bigint AS total_bytes,
                          count(*) AS partitions
                   FROM (
                       SELECT c.oid FROM pg_catalog.pg_partition_tree($1::bigint::oid) t
                       JOIN pg_catalog.pg_class c ON c.oid=t.relid
                       JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
                       WHERE t.isleaf AND c.relkind='r'
                         AND pg_catalog.has_schema_privilege(n.oid, 'USAGE')
                         AND pg_catalog.has_table_privilege(c.oid, 'SELECT')
                       LIMIT 5001
                   ) leaves"#,
            ).bind(oid).fetch_one(&self.pool)
        ).await?;
        let partitions: i64 = get(&totals, "partitions")?;
        if partitions > 5000 {
            return Ok(None);
        }
        let bytes = |field| {
            let value: i64 = get(&totals, field)?;
            u64::try_from(value).map_err(|_| DbError::new(DbErrorKind::Internal))
        };
        Ok(Some(PartitionStorage {
            table_bytes: bytes("table_bytes")?,
            index_bytes: bytes("index_bytes")?,
            total_bytes: bytes("total_bytes")?,
        }))
    }

    async fn partition_parents(&self, namespace: &str) -> Result<Vec<PartitionLink>, DbError> {
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT pn.nspname::text AS parent_schema, p.relname::text AS parent_name,
                              c.relname::text AS child_name
                       FROM pg_catalog.pg_inherits i
                       JOIN pg_catalog.pg_class c ON c.oid = i.inhrelid
                       JOIN pg_catalog.pg_namespace cn ON cn.oid = c.relnamespace
                       JOIN pg_catalog.pg_class p ON p.oid = i.inhparent
                       JOIN pg_catalog.pg_namespace pn ON pn.oid = p.relnamespace
                       WHERE cn.nspname = $1 AND c.relispartition
                         AND pg_catalog.has_schema_privilege(cn.oid, 'USAGE')
                         AND pg_catalog.has_schema_privilege(pn.oid, 'USAGE')
                         AND pg_catalog.has_table_privilege(c.oid, 'SELECT')
                         AND pg_catalog.has_table_privilege(p.oid, 'SELECT')"#,
                )
                .bind(namespace)
                .fetch_all(&self.pool),
            )
            .await?;
        rows.iter()
            .map(|row| {
                Ok(PartitionLink {
                    parent: RelationId {
                        namespace: get(row, "parent_schema")?,
                        name: get(row, "parent_name")?,
                    },
                    child: RelationId {
                        namespace: namespace.to_string(),
                        name: get(row, "child_name")?,
                    },
                    bound: None,
                })
            })
            .collect()
    }

    async fn partition_children(
        &self,
        parent: &RelationId,
    ) -> Result<CatalogList<Relation>, DbError> {
        const MAX_CHILDREN: i64 = 5000;
        let oid = self.relation_oid(parent).await?;
        let rows = self
            .bounded(
                sqlx::query(
                    r#"SELECT cn.nspname::text AS schema, c.relname::text AS name, c.relkind::text AS kind
                       FROM pg_catalog.pg_inherits i
                       JOIN pg_catalog.pg_class c ON c.oid = i.inhrelid
                       JOIN pg_catalog.pg_namespace cn ON cn.oid = c.relnamespace
                       WHERE i.inhparent::bigint = $1 AND c.relispartition
                         AND pg_catalog.has_schema_privilege(cn.oid, 'USAGE')
                         AND pg_catalog.has_table_privilege(c.oid, 'SELECT')
                       ORDER BY cn.nspname COLLATE "C", c.relname COLLATE "C" LIMIT $2"#,
                )
                .bind(oid)
                .bind(MAX_CHILDREN + 1)
                .fetch_all(&self.pool),
            )
            .await?;
        Ok(capped(
            rows.iter()
                .map(|row| {
                    let kind: String = get(row, "kind")?;
                    Ok(Relation {
                        id: RelationId {
                            namespace: get(row, "schema")?,
                            name: get(row, "name")?,
                        },
                        kind: supported(&kind, true)?,
                    })
                })
                .collect::<Result<Vec<_>, DbError>>()?,
            MAX_CHILDREN,
        ))
    }

    async fn list_advanced(&self, namespace: &str) -> Result<CatalogList<CatalogObject>, DbError> {
        PgCatalog::list_advanced(self, namespace).await
    }
    async fn list_object_names(
        &self,
        namespace: &str,
    ) -> Result<CatalogList<CatalogObject>, DbError> {
        self.catalog_objects(namespace, false, None).await
    }

    async fn describe_object(
        &self,
        namespace: &str,
        kind: CatalogObjectKind,
        name: &str,
    ) -> Result<Option<CatalogObject>, DbError> {
        Ok(self
            .catalog_objects(namespace, true, Some((kind, name)))
            .await?
            .items
            .into_iter()
            .next())
    }

    async fn advanced_overview(&self) -> Result<Overview, DbError> {
        PgCatalog::advanced_overview(self).await
    }
    async fn relation_statistics(&self, id: &RelationId) -> Result<RelationStats, DbError> {
        PgCatalog::relation_statistics(self, id).await
    }
    async fn fetch_rows(&self, id: &RelationId, opts: RowOptions) -> Result<RowPage, DbError> {
        PgCatalog::fetch_rows(self, id, opts).await
    }
    async fn postgis_schema(&self) -> Result<Option<String>, DbError> {
        PgCatalog::postgis_schema(self).await
    }
}

fn finish_cell(text: Option<String>) -> crate::db::types::CellValue {
    use crate::db::types::{CellValue, MAX_CELL_CHARS};
    match text {
        None => CellValue {
            text: None,
            truncated: false,
        },
        Some(text) => {
            let truncated = text.chars().count() > MAX_CELL_CHARS;
            CellValue {
                text: Some(text.chars().take(MAX_CELL_CHARS).collect()),
                truncated,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relation_kinds_preserve_partitions_and_views() {
        assert_eq!(
            supported("p", false).unwrap(),
            RelationKind::PartitionedTable
        );
        assert_eq!(supported("r", true).unwrap(), RelationKind::Partition);
        assert_eq!(
            supported("m", false).unwrap(),
            RelationKind::MaterializedView
        );
        assert_eq!(supported("f", false).unwrap(), RelationKind::ForeignTable);
        assert!(supported("S", false).is_err());
    }
    #[test]
    fn system_schemas_are_never_navigable() {
        assert!(PgCatalog::user_schema("pg_catalog").is_err());
        assert!(PgCatalog::user_schema("pg_toast").is_err());
        assert!(PgCatalog::user_schema("information_schema").is_err());
        assert!(PgCatalog::user_schema("public").is_ok());
        assert!(PgCatalog::user_schema("CuaDB Mixed").is_ok());
    }
    #[test]
    fn truncation_is_explicit_and_stable() {
        assert_eq!(
            capped(vec![1, 2, 3], 2),
            CatalogList {
                items: vec![1, 2],
                truncated: true
            }
        );
        assert_eq!(available_bytes(None), Availability::Unavailable);
        assert_eq!(available_bytes(Some(-1)), Availability::Unavailable);
        assert_eq!(available_bytes(Some(0)), Availability::Available(0));
    }
}
