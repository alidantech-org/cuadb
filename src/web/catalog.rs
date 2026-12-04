//! Read-only, permission-aware catalog HTMX fragments.
//! The backend alone chooses SQL; requests can only select object identifiers.
use askama::Template;
use axum::{
    extract::{Query, State},
    http::{HeaderValue, header},
    response::{Html, IntoResponse, Response},
};

use crate::{
    auth::{Action, Resource},
    db::types::{
        Availability, CatalogList, CatalogObjectKind, ColumnDetail, Constraint, DbError,
        DbErrorKind, Engine, Index, PartitionLink, RelationId, RelationKind, RelationStats,
    },
    error::{AppError, ErrorKind},
    state::{AppState, Lookup, checked_profile},
    web::auth::Auth,
};

#[derive(Clone)]
struct DisplayRow {
    title: String,
    description: String,
    href: String,
}

#[derive(Template)]
#[template(path = "components/catalog.html")]
struct CatalogTemplate {
    title: String,
    rows: Vec<DisplayRow>,
    truncated: bool,
    note: &'static str,
    relation: Option<RelationLinks>,
    data_active: bool,
    structure_active: bool,
    indexes_active: bool,
}
pub(super) struct RelationLinks {
    pub(super) data: String,
    pub(super) structure: String,
    pub(super) indexes: String,
}
#[derive(Template)]
#[template(path = "components/structure_page.html")]
struct StructureTemplate {
    title: String,
    active: &'static str,
    links: RelationLinks,
    columns: Vec<StructureColumn>,
    constraints: Vec<StructureConstraint>,
    partitions: Vec<StructurePartition>,
    truncated: bool,
}
struct StructureColumn {
    position: i16,
    name: String,
    native_type: String,
    nullable: bool,
    key: String,
    generation: String,
    /// `schema.table.column` of a single-column foreign key, shown as a link.
    references: String,
    ref_href: String,
    comment: String,
}
struct StructureConstraint {
    name: String,
    kind: String,
    columns: String,
    references: String,
    definition: String,
}
struct StructurePartition {
    parent: String,
    child: String,
    bound: String,
}
#[derive(Template)]
#[template(path = "components/indexes_page.html")]
struct IndexesTemplate {
    title: String,
    active: &'static str,
    links: RelationLinks,
    indexes: Vec<IndexView>,
    statistics: Vec<StatisticView>,
    count_href: String,
    truncated: bool,
}
struct IndexView {
    name: String,
    kind: String,
    columns: String,
    valid: bool,
    predicate: String,
    definition: String,
    unique: bool,
}
struct StatisticView {
    name: String,
    value: String,
    meaning: String,
}

#[derive(Template)]
#[template(path = "components/schema_tree.html")]
struct SchemaTreeTemplate {
    new_schema: bool,
    schemas: Vec<SchemaItem>,
    note: String,
    overview_href: String,
    details: bool,
    can_manage: bool,
    profile: String,
}
#[derive(Clone)]
struct SchemaItem {
    name: String,
    href: String,
    /// "11 tables · 80.6 MB" when the engine reports it.
    summary: String,
    tables: i64,
    bytes: i64,
}
#[derive(Template)]
#[template(path = "components/relation_tree.html")]
struct RelationTreeTemplate {
    grouped: bool,
    branch: bool,
    view_count: usize,
    has_views: bool,
    schema: String,
    objects_href: String,
    relations: Vec<RelationItem>,
    note: String,
    /// The bounded catalog list was cut off; tell the user even when rows exist.
    truncated: bool,
    next_href: String,
    can_manage: bool,
    profile: String,
}
struct RelationItem {
    name: String,
    schema: String,
    kind: String,
    href: String,
    cols_href: String,
    partitions_href: String,
    label: String,
    is_view: bool,
    /// `~9 rows`, empty when the engine has no estimate.
    rows_label: String,
    size_label: String,
    rows: i64,
    bytes: i64,
}

fn err(db: DbError) -> AppError {
    AppError::new(match db.kind {
        DbErrorKind::InvalidIdentifier => ErrorKind::InvalidInput,
        DbErrorKind::PermissionDenied => ErrorKind::Forbidden,
        DbErrorKind::TimedOut => ErrorKind::TimedOut,
        DbErrorKind::ConnectionUnavailable | DbErrorKind::AuthenticationFailed => {
            ErrorKind::DatabaseUnavailable
        }
        DbErrorKind::Unsupported => ErrorKind::InvalidInput,
        DbErrorKind::Rejected => ErrorKind::Rejected,
        DbErrorKind::Conflict => ErrorKind::Conflict,
        DbErrorKind::Cancelled => ErrorKind::Cancelled,
        DbErrorKind::Internal => ErrorKind::Internal,
    })
}
fn catalog(
    state: &AppState,
    profile: Option<&str>,
) -> Result<std::sync::Arc<dyn crate::db::adapter::DatabaseAdapter>, AppError> {
    state.adapter(profile)
}
/// `&profile=<id>` suffix keeping navigation on the selected profile.
fn profile_arg(profile: Option<&str>) -> String {
    profile.map_or(String::new(), |id| format!("&profile={}", url_arg(id)))
}
fn fragment(
    title: String,
    rows: Vec<DisplayRow>,
    truncated: bool,
    note: &'static str,
) -> Result<Response, AppError> {
    let body = CatalogTemplate {
        title,
        rows,
        truncated,
        note,
        relation: None,
        data_active: false,
        structure_active: false,
        indexes_active: false,
    }
    .render()
    .map_err(|_| AppError::template())?;
    let mut response = Html(body).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}
pub(super) fn relation_links(id: &RelationId, profile: Option<&str>) -> RelationLinks {
    RelationLinks {
        data: relation_url("data", id, profile),
        structure: relation_url("structure", id, profile),
        indexes: relation_url("indexes", id, profile),
    }
}
fn metadata_response<T: Template>(view: T) -> Result<Response, AppError> {
    tree_response(view)
}
fn statistic_views(
    stats: &RelationStats,
    engine: Engine,
    partition_total: bool,
) -> Vec<StatisticView> {
    let relation_kind = match &stats.relation_kind {
        Availability::Available(kind) => format!("{kind:?}"),
        Availability::Unavailable => "Unavailable".into(),
    };
    let postgres = engine == Engine::PostgreSql;
    let bytes = |value: &Availability<u64>| match value {
        Availability::Available(value) => format!("{value} bytes"),
        Availability::Unavailable => "Unavailable".to_string(),
    };
    let storage_note = |postgres_note: &str| {
        if partition_total {
            format!(
                "{postgres_note} across visible local leaf partitions. Foreign storage excluded."
            )
        } else if postgres {
            format!("{postgres_note} as measured by PostgreSQL.")
        } else {
            "Engine-reported storage when available".to_string()
        }
    };
    vec![
        StatisticView {
            name: "Relation type".into(),
            value: relation_kind,
            meaning: "Database-reported relation classification".into(),
        },
        StatisticView {
            name: "Estimated rows".into(),
            value: availability(&stats.estimated_rows),
            meaning: "Planner estimate. It can lag behind inserts and deletes.".into(),
        },
        StatisticView {
            name: "Table data size".into(),
            value: bytes(&stats.table_bytes),
            meaning: storage_note("Allocated table and TOAST storage"),
        },
        StatisticView {
            name: "Index size".into(),
            value: bytes(&stats.index_bytes),
            meaning: storage_note("Allocated index storage"),
        },
        StatisticView {
            name: "Total size".into(),
            value: bytes(&stats.total_bytes),
            meaning: storage_note("Allocated storage, including indexes and TOAST"),
        },
    ]
}

fn exact_count_location(
    id: &RelationId,
    profile: Option<&str>,
    kind: &Availability<RelationKind>,
    engine: Engine,
) -> String {
    if matches!(
        (engine, kind),
        (
            Engine::PostgreSql,
            Availability::Available(
                RelationKind::Table
                    | RelationKind::PartitionedTable
                    | RelationKind::MaterializedView
            )
        ) | (Engine::Sqlite, Availability::Available(RelationKind::Table))
    ) {
        relation_url("count", id, profile)
    } else {
        String::new()
    }
}

fn tree_response<T: Template>(view: T) -> Result<Response, AppError> {
    let body = view.render().map_err(|_| AppError::template())?;
    let mut response = Html(body).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}
fn row(
    title: impl Into<String>,
    description: impl Into<String>,
    href: impl Into<String>,
) -> DisplayRow {
    DisplayRow {
        title: title.into(),
        description: description.into(),
        href: href.into(),
    }
}
fn url_arg(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}
fn relation_url(route: &str, id: &RelationId, profile: Option<&str>) -> String {
    format!(
        "/catalog/{route}?schema={}&relation={}{}",
        url_arg(&id.namespace),
        url_arg(&id.name),
        profile_arg(profile)
    )
}
fn availability<T: std::fmt::Display>(value: &Availability<T>) -> String {
    match value {
        Availability::Available(n) => n.to_string(),
        Availability::Unavailable => "Unavailable".to_string(),
    }
}
fn structure_column(detail: ColumnDetail) -> StructureColumn {
    let column = detail.column;
    let mut native_type = column.native_type;
    if let Some(domain) = detail.domain {
        native_type.push_str(&format!(" · domain {domain}"));
    }
    if let Availability::Available(labels) = detail.enum_values {
        native_type.push_str(&format!(" · enum ({})", labels.join(", ")));
    }
    let key = if column.primary_key {
        "Primary key"
    } else if detail.unique_key {
        "Unique key"
    } else {
        "—"
    };
    let mut generation = Vec::new();
    if let Some(identity) = detail.identity {
        generation.push(format!("Identity {identity}"));
    }
    if let Some(generated) = detail.generated {
        generation.push(format!("Generated {generated}"));
    }
    if let Some(default) = column.default_expression {
        generation.push(format!("Default {default}"));
    }
    StructureColumn {
        position: detail.position,
        name: column.name,
        native_type,
        nullable: column.nullable,
        key: key.into(),
        generation: if generation.is_empty() {
            "—".into()
        } else {
            generation.join(" · ")
        },
        references: String::new(),
        ref_href: String::new(),
        comment: detail.comment.unwrap_or_default(),
    }
}
fn structure_constraint(constraint: Constraint) -> StructureConstraint {
    let references = constraint.references.map_or_else(
        || "—".to_string(),
        |relation| {
            format!(
                "{}.{} ({})",
                relation.namespace,
                relation.name,
                constraint.referenced_columns.join(", ")
            )
        },
    );
    StructureConstraint {
        name: constraint.name,
        kind: format!("{:?}", constraint.kind),
        columns: constraint.columns.join(", "),
        references,
        definition: constraint.definition,
    }
}
fn structure_partition(partition: PartitionLink) -> StructurePartition {
    StructurePartition {
        parent: format!("{}.{}", partition.parent.namespace, partition.parent.name),
        child: format!("{}.{}", partition.child.namespace, partition.child.name),
        bound: partition.bound.unwrap_or_else(|| "Unavailable".into()),
    }
}
fn index_view(index: Index) -> IndexView {
    IndexView {
        name: index.name,
        kind: if index.primary {
            "Primary".into()
        } else if index.unique {
            "Unique".into()
        } else {
            "Index".into()
        },
        columns: index.columns_or_expressions.join(", "),
        valid: index.valid,
        predicate: index.predicate.unwrap_or_else(|| "—".into()),
        definition: index.definition,
        unique: index.unique || index.primary,
    }
}
fn validate_name(name: &str) -> Result<(), AppError> {
    if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
        return Err(AppError::new(ErrorKind::InvalidInput));
    }
    Ok(())
}
#[cfg(test)]
fn params(raw: Option<String>, relation: bool) -> Result<(String, Option<String>), AppError> {
    let raw = raw.ok_or(AppError::new(ErrorKind::InvalidInput))?;
    if raw.len() > 512 {
        return Err(AppError::new(ErrorKind::InvalidInput));
    }
    let mut schema: Option<String> = None;
    let mut name: Option<String> = None;
    for (k, v) in url::form_urlencoded::parse(raw.as_bytes()) {
        validate_name(&v)?;
        match k.as_ref() {
            "schema" if schema.is_none() => schema = Some(v.into_owned()),
            "relation" if name.is_none() => name = Some(v.into_owned()),
            _ => return Err(AppError::new(ErrorKind::InvalidInput)),
        }
    }
    let schema = schema.ok_or(AppError::new(ErrorKind::InvalidInput))?;
    if relation && name.is_none() {
        return Err(AppError::new(ErrorKind::InvalidInput));
    }
    if !relation && name.is_some() {
        return Err(AppError::new(ErrorKind::InvalidInput));
    }
    Ok((schema, name))
}
#[cfg(test)]
fn relation(raw: Option<String>) -> Result<RelationId, AppError> {
    let (namespace, name) = params(raw, true)?;
    Ok(RelationId {
        namespace,
        name: name.expect("checked above"),
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaQuery {
    schema: String,
    /// Optional literal, case-insensitive name filter (no wildcards).
    q: Option<String>,
    /// Trusted connection profile id; absent means the default profile.
    profile: Option<String>,
    /// Group tables and views under headings.
    group: Option<String>,
    /// Fetch the direct partitions of this relation in the requested schema.
    parent: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
    /// Load estimated row and size metadata after relation names are visible.
    details: Option<bool>,
}

fn fuzzy_distance(a: &str, b: &str) -> usize {
    let mut previous: Vec<usize> = (0..=b.chars().count()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut current = vec![i + 1; previous.len()];
        for (j, cb) in b.chars().enumerate() {
            current[j + 1] = (current[j] + 1)
                .min(previous[j + 1] + 1)
                .min(previous[j] + usize::from(ca != cb));
        }
        previous = current;
    }
    *previous.last().unwrap_or(&usize::MAX)
}

fn relation_match_score(query: &str, name: &str, schema: &str) -> Option<usize> {
    let qualified = format!("{schema}.{name}");
    if name == query || qualified == query {
        return Some(0);
    }
    if name.starts_with(query) || qualified.starts_with(query) {
        return Some(1);
    }
    if name.contains(query) || qualified.contains(query) {
        return Some(2);
    }
    let threshold = (query.chars().count() / 3).max(1);
    let best = [name, schema, qualified.as_str()]
        .into_iter()
        .map(|candidate| fuzzy_distance(query, candidate))
        .min()?;
    (best <= threshold).then_some(3 + best)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationQuery {
    schema: String,
    relation: String,
    profile: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileQuery {
    pub(crate) profile: Option<String>,
    details: Option<bool>,
}

fn checked_query_name(value: String) -> Result<String, AppError> {
    validate_name(&value)?;
    Ok(value)
}

fn visible<T, F>(items: CatalogList<T>, f: F) -> (Vec<DisplayRow>, bool)
where
    F: Fn(T) -> DisplayRow,
{
    (items.items.into_iter().map(f).collect(), items.truncated)
}

pub async fn schemas(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<ProfileQuery>,
) -> Result<Response, AppError> {
    let profile = checked_profile(query.profile)?;
    let profile = profile.as_deref();
    let pid = state.effective_profile(profile);
    let c = match state.catalog_for(profile) {
        Lookup::Found(c) => {
            auth.authorize(&state, Action::View, &Resource::profile(&pid))
                .await?;
            crate::auth::audit_profile_access(&state, &auth.0, &pid).await;
            c
        }
        Lookup::Unknown => return Err(AppError::new(ErrorKind::UnknownProfile)),
        Lookup::NotConfigured => {
            return tree_response(SchemaTreeTemplate {
                overview_href: String::new(),
                schemas: vec![],
                note: "Not configured. Set CUADB_DATABASE_URL or CUADB_PROFILES_FILE on the server to browse the catalog."
                    .into(),
                details: false,
                new_schema: false,
                can_manage: false,
                profile: pid,
            });
        }
    };
    let entries = match c.list_schemas().await {
        Ok(entries) => entries,
        Err(db) => {
            return tree_response(SchemaTreeTemplate {
                overview_href: String::new(),
                schemas: vec![],
                note: match db.kind {
                    DbErrorKind::PermissionDenied => {
                        "Insufficient permissions to read the catalog.".into()
                    }
                    DbErrorKind::TimedOut => "The database catalog did not respond in time.".into(),
                    _ => "The configured database is unavailable.".into(),
                },
                details: false,
                new_schema: false,
                can_manage: false,
                profile: pid,
            });
        }
    };
    let truncated = entries.truncated;
    let details = query.details.unwrap_or(false);
    let summaries: std::collections::HashMap<String, crate::db::types::SchemaSummary> = if details {
        c.schema_summaries()
            .await
            .map(|list| list.into_iter().map(|s| (s.name.clone(), s)).collect())
            .unwrap_or_default()
    } else {
        std::collections::HashMap::new()
    };
    let schemas: Vec<SchemaItem> = entries
        .items
        .into_iter()
        .filter(|schema| auth.0.can_see_schema(&pid, &schema.name))
        .map(|schema| {
            let summary = summaries
                .get(&schema.name)
                .filter(|_| auth.0.allows_wide(Action::View, &pid, Some(&schema.name)));
            SchemaItem {
                href: format!(
                    "/catalog/relations?schema={}{}",
                    url_arg(&schema.name),
                    profile_arg(profile)
                ),
                summary: summary.map_or_else(String::new, |s| {
                    let tables = if s.tables == 1 {
                        "1 table".to_string()
                    } else {
                        format!("{} tables", s.tables)
                    };
                    match (s.tables, s.bytes) {
                        (0, Some(bytes)) => human_bytes(bytes),
                        (_, Some(bytes)) => format!("{tables} · {}", human_bytes(bytes)),
                        (_, None) => tables,
                    }
                }),
                tables: summary.map_or(-1, |s| i64::from(s.tables)),
                bytes: summary
                    .and_then(|s| s.bytes)
                    .map_or(-1, |b| i64::try_from(b).unwrap_or(i64::MAX)),
                name: schema.name,
            }
        })
        .collect();
    let schemas_empty = schemas.is_empty();
    let can_manage = auth.0.allows_wide(Action::Sql, &pid, None)
        && state
            .workspace_for(profile)
            .is_some_and(|workspace| workspace.writable());
    let new_schema = can_manage
        && state
            .profile_engine(profile)
            .await
            .is_some_and(|engine| engine == crate::db::types::Engine::PostgreSql);
    tree_response(SchemaTreeTemplate {
        new_schema,
        overview_href: if c.supports(crate::db::types::Capability::StorageSizes)
            && auth.0.allows_wide(Action::View, &pid, None)
        {
            format!(
                "/catalog/overview?{}",
                profile_arg(profile).trim_start_matches('&')
            )
        } else {
            String::new()
        },
        schemas,
        details,
        can_manage,
        profile: pid.clone(),
        note: if truncated {
            "Only schemas with USAGE are listed; the bounded list is incomplete.".into()
        } else if !auth.0.is_open() && schemas_empty {
            "No databases assigned yet. Ask an administrator for access.".into()
        } else {
            "Only schemas with USAGE privileges are listed; empty schemas remain visible.".into()
        },
    })
}
pub async fn relations(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<SchemaQuery>,
) -> Result<Response, AppError> {
    let schema = checked_query_name(query.schema)?;
    let profile = checked_profile(query.profile)?;
    let profile = profile.as_deref();
    let pid = state.effective_profile(profile);
    if !auth.0.can_see_schema(&pid, &schema) {
        auth.denied(&state, Action::View, &format!("{pid}/{schema}"))
            .await;
        return Err(AppError::new(ErrorKind::Forbidden));
    }
    let needle = match query.q {
        Some(q) if q.is_empty() => None,
        Some(q) if q.chars().count() > 64 || q.chars().any(char::is_control) => {
            return Err(AppError::new(ErrorKind::InvalidInput));
        }
        Some(q) => Some(q.to_lowercase()),
        None => None,
    };
    let adapter = catalog(&state, profile)?;
    let grouped = query.group.as_deref() == Some("1");
    let parent = query.parent.map(checked_query_name).transpose()?;
    let branch = parent.is_some();
    let entries = if let Some(parent) = &parent {
        let resource = Resource::relation(&pid, &schema, parent);
        auth.authorize(&state, Action::View, &resource).await?;
        adapter
            .partition_children(&RelationId {
                namespace: schema.clone(),
                name: parent.clone(),
            })
            .await
            .map_err(err)?
    } else {
        adapter.list_relations(&schema).await.map_err(err)?
    };
    let nested = if grouped && !branch && needle.is_none() {
        adapter
            .partition_parents(&schema)
            .await
            .map_err(err)?
            .into_iter()
            .filter(|link| {
                auth.0.allows(
                    Action::View,
                    &Resource::relation(&pid, &link.parent.namespace, &link.parent.name),
                )
            })
            .map(|link| link.child.name)
            .collect::<std::collections::HashSet<_>>()
    } else {
        std::collections::HashSet::new()
    };
    let details = query.details.unwrap_or(false) && !branch;
    let sizes: std::collections::HashMap<String, crate::db::types::RelationSize> = if details {
        adapter
            .relation_sizes(&schema)
            .await
            .map(|list| list.into_iter().map(|s| (s.name.clone(), s)).collect())
            .unwrap_or_default()
    } else {
        std::collections::HashMap::new()
    };
    let mut matches = entries
        .items
        .into_iter()
        .filter(|relation| {
            !nested.contains(&relation.id.name)
                && auth.0.allows(
                    Action::View,
                    &Resource::relation(&pid, &relation.id.namespace, &relation.id.name),
                )
        })
        .filter_map(|relation| {
            let score = needle.as_ref().and_then(|n| {
                relation_match_score(n, &relation.id.name.to_lowercase(), &schema.to_lowercase())
            });
            (needle.is_none() || score.is_some()).then_some((score.unwrap_or(0), relation))
        })
        .collect::<Vec<_>>();
    matches.sort_by(|(sa, a), (sb, b)| {
        sa.cmp(sb)
            .then_with(|| a.id.name.to_lowercase().cmp(&b.id.name.to_lowercase()))
    });
    let total = matches.len();
    let view_count = matches
        .iter()
        .filter(|(_, relation)| {
            matches!(
                relation.kind,
                RelationKind::View | RelationKind::MaterializedView
            )
        })
        .count();
    let offset = query.offset.unwrap_or(0).min(total);
    let limit = query.limit.unwrap_or(200).clamp(1, 500);
    let next_offset = (offset + limit).min(total);
    let truncated = entries.truncated || next_offset < total;
    let relations = matches
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(_, relation)| {
            let relation_size = sizes.get(&relation.id.name);
            let partitions_href = if relation.kind == RelationKind::PartitionedTable {
                format!(
                    "/catalog/relations?schema={}&parent={}{}",
                    url_arg(&relation.id.namespace),
                    url_arg(&relation.id.name),
                    profile_arg(profile)
                )
            } else {
                String::new()
            };
            let kind = match relation.kind {
                RelationKind::PartitionedTable => "Partitioned table".into(),
                RelationKind::MaterializedView => "Materialized view".into(),
                RelationKind::ForeignTable if branch => "Foreign partition".into(),
                RelationKind::ForeignTable => "Foreign table".into(),
                kind => format!("{kind:?}"),
            };
            RelationItem {
                name: relation.id.name.clone(),
                schema: relation.id.namespace.clone(),
                is_view: matches!(
                    relation.kind,
                    RelationKind::View | RelationKind::MaterializedView
                ),
                label: if branch && relation.id.namespace != schema {
                    format!("{}.{}", relation.id.namespace, relation.id.name)
                } else {
                    relation.id.name.clone()
                },
                partitions_href,
                kind,
                href: relation_url("data", &relation.id, profile),
                cols_href: relation_url("columns", &relation.id, profile),
                rows_label: relation_size
                    .and_then(|s| s.rows)
                    .map_or_else(String::new, |n| format!("{} rows", abbrev_count(n))),
                size_label: relation_size
                    .and_then(|s| s.bytes)
                    .map_or_else(String::new, human_bytes),
                rows: relation_size.and_then(|s| s.rows).unwrap_or(-1),
                bytes: relation_size
                    .and_then(|s| s.bytes)
                    .map_or(-1, |b| i64::try_from(b).unwrap_or(i64::MAX)),
            }
        })
        .collect::<Vec<_>>();
    let can_manage = auth.0.allows_wide(Action::Sql, &pid, None)
        && state
            .workspace_for(profile)
            .is_some_and(|workspace| workspace.writable());
    tree_response(RelationTreeTemplate {
        grouped,
        branch,
        view_count,
        has_views: relations.iter().any(|relation| relation.is_view),
        objects_href: if grouped
            && !branch
            && needle.is_none()
            && auth.0.allows_wide(Action::View, &pid, Some(&schema))
            && [
                crate::db::types::Capability::Routines,
                crate::db::types::Capability::Sequences,
                crate::db::types::Capability::UserTypes,
                crate::db::types::Capability::Triggers,
            ]
            .into_iter()
            .any(|capability| adapter.supports(capability))
        {
            format!(
                "/catalog/objects?schema={}{}",
                url_arg(&schema),
                profile_arg(profile)
            )
        } else {
            String::new()
        },
        schema: schema.clone(),
        relations,
        truncated,
        next_href: if next_offset < total {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            q.append_pair("schema", &schema);
            q.append_pair("offset", &next_offset.to_string());
            q.append_pair("limit", &limit.to_string());
            if let Some(needle) = needle.as_deref() {
                q.append_pair("q", needle);
            }
            if grouped {
                q.append_pair("group", "1");
            }
            if let Some(parent) = &parent {
                q.append_pair("parent", parent);
            }
            if let Some(profile) = profile {
                q.append_pair("profile", profile);
            }
            format!("/catalog/relations?{}", q.finish())
        } else {
            String::new()
        },
        can_manage,
        profile: pid,
        note: if truncated {
            "Only SELECT-visible relations are listed; the bounded list (and any search over it) is incomplete.".into()
        } else if branch {
            "No partitions are visible for this table.".into()
        } else if needle.is_some() {
            "No visible relations match this search.".into()
        } else {
            "Only relations with SELECT privilege are listed.".into()
        },
    })
}
pub async fn structure(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<RelationQuery>,
) -> Result<Response, AppError> {
    let id = RelationId {
        namespace: checked_query_name(query.schema)?,
        name: checked_query_name(query.relation)?,
    };
    let profile = checked_profile(query.profile)?;
    let profile = profile.as_deref();
    let pid = state.effective_profile(profile);
    auth.authorize(
        &state,
        Action::View,
        &Resource::relation(&pid, &id.namespace, &id.name),
    )
    .await?;
    let c = catalog(&state, profile)?;
    let (cols, constraints, partitions) = tokio::try_join!(
        c.describe_columns(&id),
        c.list_constraints(&id),
        c.list_partitions(&id),
    )
    .map_err(err)?;
    let truncated = cols.truncated || constraints.truncated || partitions.truncated;
    let mut columns = cols
        .items
        .into_iter()
        .map(structure_column)
        .collect::<Vec<_>>();
    columns.sort_by_key(|column| column.position);
    // Single-column foreign keys become the column's "References" link.
    for constraint in &constraints.items {
        if constraint.kind != crate::db::types::ConstraintKind::ForeignKey
            || constraint.columns.len() != 1
        {
            continue;
        }
        let (Some(target), Some(column)) = (
            constraint.references.as_ref(),
            columns.iter_mut().find(|c| c.name == constraint.columns[0]),
        ) else {
            continue;
        };
        column.references = format!(
            "{}.{}{}",
            target.namespace,
            target.name,
            constraint
                .referenced_columns
                .first()
                .map_or(String::new(), |c| format!(".{c}"))
        );
        column.ref_href = relation_url("data", target, profile);
    }
    let constraints = constraints
        .items
        .into_iter()
        .map(structure_constraint)
        .collect();
    let partitions = partitions
        .items
        .into_iter()
        .map(structure_partition)
        .collect();
    metadata_response(StructureTemplate {
        active: "structure",
        title: format!("Structure · {}.{}", id.namespace, id.name),
        links: relation_links(&id, profile),
        columns,
        constraints,
        partitions,
        truncated,
    })
}
/// Relations in the same schema whose foreign keys point here. Bounded to the first 50
/// visible relations, so it is a hint, not a complete dependency graph.
async fn referencing(
    c: &std::sync::Arc<dyn crate::db::adapter::DatabaseAdapter>,
    id: &RelationId,
    auth: &Auth,
    pid: &str,
) -> Option<Vec<String>> {
    let list = c.list_relations(&id.namespace).await.ok()?;
    let mut found = Vec::new();
    for relation in list.items.into_iter().take(50) {
        if relation.id == *id
            || !auth.0.allows(
                Action::View,
                &Resource::relation(pid, &relation.id.namespace, &relation.id.name),
            )
        {
            continue;
        }
        let Ok(constraints) = c.list_constraints(&relation.id).await else {
            continue;
        };
        if constraints.items.iter().any(|k| {
            k.kind == crate::db::types::ConstraintKind::ForeignKey
                && k.references.as_ref() == Some(id)
        }) {
            found.push(relation.id.name);
        }
    }
    Some(found)
}
async fn referenced_by(
    c: &std::sync::Arc<dyn crate::db::adapter::DatabaseAdapter>,
    id: &RelationId,
    auth: &Auth,
    pid: &str,
) -> StatisticView {
    let meaning =
        "Same-schema foreign keys that point at this relation (first 50 visible relations)"
            .to_string();
    match referencing(c, id, auth, pid).await {
        None => StatisticView {
            name: "Referenced by".into(),
            value: "Unavailable".into(),
            meaning,
        },
        Some(found) => StatisticView {
            name: "Referenced by".into(),
            value: if found.is_empty() {
                "—".into()
            } else {
                found.join(", ")
            },
            meaning,
        },
    }
}

struct PreviewColumn {
    name: String,
    native_type: String,
    pk: bool,
}

#[derive(Template)]
#[template(path = "components/columns_preview.html")]
struct ColumnsPreviewTemplate {
    columns: Vec<PreviewColumn>,
    truncated: bool,
}

/// Advanced explorer: the columns of a table, shown under it in the sidebar.
pub async fn columns(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<RelationQuery>,
) -> Result<Response, AppError> {
    let id = RelationId {
        namespace: checked_query_name(query.schema)?,
        name: checked_query_name(query.relation)?,
    };
    let profile = checked_profile(query.profile)?;
    let pid = state.effective_profile(profile.as_deref());
    auth.authorize(
        &state,
        Action::View,
        &Resource::relation(&pid, &id.namespace, &id.name),
    )
    .await?;
    let list = catalog(&state, profile.as_deref())?
        .describe_columns(&id)
        .await
        .map_err(err)?;
    let truncated = list.truncated;
    let mut columns: Vec<_> = list.items;
    columns.sort_by_key(|c| c.position);
    tree_response(ColumnsPreviewTemplate {
        columns: columns
            .into_iter()
            .map(|c| PreviewColumn {
                pk: c.column.primary_key,
                name: c.column.name,
                native_type: c.column.native_type,
            })
            .collect(),
        truncated,
    })
}

#[derive(Template)]
#[template(path = "components/relation_links.html")]
struct RelationLinksTemplate {
    outgoing: Vec<(String, String)>,
    incoming: Vec<(String, String)>,
}

/// Tables linked to one relation by foreign keys, for the export selection highlight.
pub async fn links(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<RelationQuery>,
) -> Result<Response, AppError> {
    let id = RelationId {
        namespace: checked_query_name(query.schema)?,
        name: checked_query_name(query.relation)?,
    };
    let profile = checked_profile(query.profile)?;
    let pid = state.effective_profile(profile.as_deref());
    auth.authorize(
        &state,
        Action::View,
        &Resource::relation(&pid, &id.namespace, &id.name),
    )
    .await?;
    let c = catalog(&state, profile.as_deref())?;
    let mut outgoing = Vec::new();
    if let Ok(list) = c.list_constraints(&id).await {
        for k in list.items {
            if k.kind != crate::db::types::ConstraintKind::ForeignKey {
                continue;
            }
            if let Some(target) = k.references
                && auth.0.allows(
                    Action::View,
                    &Resource::relation(&pid, &target.namespace, &target.name),
                )
                && !outgoing.contains(&(target.namespace.clone(), target.name.clone()))
            {
                outgoing.push((target.namespace, target.name));
            }
        }
    }
    let incoming = referencing(&c, &id, &auth, &pid)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|name| (id.namespace.clone(), name))
        .collect();
    tree_response(RelationLinksTemplate { outgoing, incoming })
}

pub async fn indexes(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<RelationQuery>,
) -> Result<Response, AppError> {
    let id = RelationId {
        namespace: checked_query_name(query.schema)?,
        name: checked_query_name(query.relation)?,
    };
    let profile = checked_profile(query.profile)?;
    let profile = profile.as_deref();
    let pid = state.effective_profile(profile);
    auth.authorize(
        &state,
        Action::View,
        &Resource::relation(&pid, &id.namespace, &id.name),
    )
    .await?;
    let c = catalog(&state, profile)?;
    let (entries, mut stats) =
        tokio::try_join!(c.list_indexes(&id), c.relation_statistics(&id)).map_err(err)?;
    let mut partition_total = false;
    if stats.relation_kind == Availability::Available(RelationKind::PartitionedTable)
        && auth.0.allows_wide(Action::View, &pid, None)
        && let Ok(Some(size)) = c.partition_storage(&id).await
    {
        stats.table_bytes = Availability::Available(size.table_bytes);
        stats.index_bytes = Availability::Available(size.index_bytes);
        stats.total_bytes = Availability::Available(size.total_bytes);
        partition_total = true;
    }
    let truncated = entries.truncated;
    let indexes = entries.items.into_iter().map(index_view).collect();
    let count_href = exact_count_location(&id, profile, &stats.relation_kind, c.engine());
    let mut statistics = statistic_views(&stats, c.engine(), partition_total);
    statistics.push(referenced_by(&c, &id, &auth, &pid).await);
    metadata_response(IndexesTemplate {
        active: "indexes",
        title: format!("Indexes · {}.{}", id.namespace, id.name),
        links: relation_links(&id, profile),
        indexes,
        statistics,
        count_href,
        truncated,
    })
}

pub async fn exact_count(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<RelationQuery>,
) -> Result<Response, AppError> {
    let id = RelationId {
        namespace: checked_query_name(query.schema)?,
        name: checked_query_name(query.relation)?,
    };
    let profile = checked_profile(query.profile)?;
    let pid = state.effective_profile(profile.as_deref());
    auth.authorize(
        &state,
        Action::View,
        &Resource::relation(&pid, &id.namespace, &id.name),
    )
    .await?;
    let message = match catalog(&state, profile.as_deref())?
        .exact_row_count(&id)
        .await
    {
        Ok(rows) => {
            let noun = if rows == 1 { "row" } else { "rows" };
            format!("{rows} visible {noun} at the time of the count")
        }
        Err(error) if error.kind == DbErrorKind::TimedOut => {
            "Counting timed out. Try again.".into()
        }
        Err(error) if error.kind == DbErrorKind::Unsupported => {
            "Exact counting is unavailable for this relation.".into()
        }
        Err(error) => return Err(err(error)),
    };
    let mut response = Html(message).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

pub async fn stats(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<RelationQuery>,
) -> Result<Response, AppError> {
    let id = RelationId {
        namespace: checked_query_name(query.schema)?,
        name: checked_query_name(query.relation)?,
    };
    let profile = checked_profile(query.profile)?;
    let profile = profile.as_deref();
    let pid = state.effective_profile(profile);
    auth.authorize(
        &state,
        Action::View,
        &Resource::relation(&pid, &id.namespace, &id.name),
    )
    .await?;
    let catalog = catalog(&state, profile)?;
    let s = catalog.relation_statistics(&id).await.map_err(err)?;
    metadata_response(IndexesTemplate {
        active: "indexes",
        title: format!("Indexes and storage · {}.{}", id.namespace, id.name),
        links: relation_links(&id, profile),
        indexes: Vec::new(),
        statistics: statistic_views(&s, catalog.engine(), false),
        count_href: exact_count_location(&id, profile, &s.relation_kind, catalog.engine()),
        truncated: false,
    })
}
pub async fn advanced(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<SchemaQuery>,
) -> Result<Response, AppError> {
    let schema = checked_query_name(query.schema)?;
    let profile = checked_profile(query.profile)?;
    let pid = state.effective_profile(profile.as_deref());
    if !auth.0.allows_wide(Action::View, &pid, Some(&schema)) {
        auth.denied(&state, Action::View, &format!("{pid}/{schema} (advanced)"))
            .await;
        return Err(AppError::new(ErrorKind::Forbidden));
    }
    let entries = catalog(&state, profile.as_deref())?
        .list_advanced(&schema)
        .await
        .map_err(err)?;
    let (rows, truncated) = visible(entries, |o| {
        row(
            format!("{:?} · {}", o.kind, o.name),
            match o.definition {
                Availability::Available(d) => d,
                Availability::Unavailable => "Definition unavailable".into(),
            },
            String::new(),
        )
    });
    fragment(
        format!("Advanced objects · {schema}"),
        rows,
        truncated,
        "Functions, procedures, sequences, types and triggers are metadata only; never executed.",
    )
}
pub(super) fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 100.0 {
        format!("{} {}", value.round() as u64, UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// `~9`, `~593.5K`, `~2.1M` for a row estimate.
pub(super) fn abbrev_count(n: i64) -> String {
    let n = n.max(0) as f64;
    if n < 1_000.0 {
        format!("~{}", n as i64)
    } else if n < 1_000_000.0 {
        format!("~{:.1}K", n / 1_000.0).replace(".0K", "K")
    } else if n < 1_000_000_000.0 {
        format!("~{:.1}M", n / 1_000_000.0).replace(".0M", "M")
    } else {
        format!("~{:.1}B", n / 1_000_000_000.0).replace(".0B", "B")
    }
}

struct Bar {
    label: String,
    href: String,
    pct: u32,
    size: String,
}

fn bars(items: Vec<(String, String, Availability<u64>)>) -> Vec<Bar> {
    let known = |a: &Availability<u64>| match a {
        Availability::Available(n) => *n,
        Availability::Unavailable => 0,
    };
    let max = items
        .iter()
        .map(|(_, _, a)| known(a))
        .max()
        .unwrap_or(0)
        .max(1);
    items
        .into_iter()
        .map(|(label, href, size)| Bar {
            pct: ((known(&size) as f64 / max as f64) * 100.0)
                .round()
                .clamp(1.0, 100.0) as u32,
            size: match &size {
                Availability::Available(n) => human_bytes(*n),
                Availability::Unavailable => "unavailable".into(),
            },
            label,
            href,
        })
        .collect()
}

#[derive(Template)]
#[template(path = "components/overview.html")]
struct OverviewTemplate {
    schemas: usize,
    relations: usize,
    extensions: Vec<String>,
    schema_bars: Vec<Bar>,
    largest: Vec<Bar>,
    truncated: bool,
}

pub async fn overview(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<ProfileQuery>,
) -> Result<Response, AppError> {
    let profile = checked_profile(query.profile)?;
    let profile = profile.as_deref();
    let pid = state.effective_profile(profile);
    if !auth.0.allows_wide(Action::View, &pid, None) {
        auth.denied(&state, Action::View, &format!("{pid} (overview)"))
            .await;
        return Err(AppError::new(ErrorKind::Forbidden));
    }
    let o = catalog(&state, profile)?
        .advanced_overview()
        .await
        .map_err(err)?;
    tree_response(OverviewTemplate {
        schemas: o.visible_schema_count,
        relations: o.visible_relation_count,
        extensions: o.extensions,
        schema_bars: bars(
            o.schema_sizes
                .items
                .into_iter()
                .map(|s| (s.namespace, String::new(), s.estimated_bytes))
                .collect(),
        ),
        largest: bars(
            o.largest_relations
                .items
                .into_iter()
                .take(8)
                .map(|(r, size)| {
                    (
                        format!("{}.{}", r.namespace, r.name),
                        relation_url("data", &r, profile),
                        size,
                    )
                })
                .collect(),
        ),
        truncated: o.truncated,
    })
}

fn kind_group(code: &str) -> &'static str {
    match code {
        "function" => "Functions",
        "procedure" => "Procedures",
        "sequence" => "Sequences",
        "type" => "Types",
        _ => "Triggers",
    }
}

struct ObjItem {
    name: String,
    kind: &'static str,
    href: String,
}
struct ObjGroup {
    label: &'static str,
    items: Vec<ObjItem>,
}

#[derive(Template)]
#[template(path = "components/object_tree.html")]
struct ObjectTreeTemplate {
    groups: Vec<ObjGroup>,
    truncated: bool,
}

/// Metadata objects available to the current principal, grouped by kind for the sidebar.
/// Engines without these objects return an empty fragment rather than an error.
pub async fn objects(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<SchemaQuery>,
) -> Result<Response, AppError> {
    let schema = checked_query_name(query.schema)?;
    let profile = checked_profile(query.profile)?;
    let pid = state.effective_profile(profile.as_deref());
    if !auth.0.allows_wide(Action::View, &pid, Some(&schema)) {
        auth.denied(&state, Action::View, &format!("{pid}/{schema} (objects)"))
            .await;
        return Err(AppError::new(ErrorKind::Forbidden));
    }
    let entries = match catalog(&state, profile.as_deref())?
        .list_object_names(&schema)
        .await
    {
        Ok(entries) => entries,
        Err(db) if db.kind == DbErrorKind::Unsupported => {
            return tree_response(ObjectTreeTemplate {
                groups: Vec::new(),
                truncated: false,
            });
        }
        Err(db) => return Err(err(db)),
    };
    let truncated = entries.truncated;
    let mut groups: Vec<ObjGroup> = ["function", "procedure", "sequence", "type", "trigger"]
        .into_iter()
        .map(|code| ObjGroup {
            label: kind_group(code),
            items: Vec::new(),
        })
        .collect();
    for object in entries.items {
        let code = object.kind.code();
        let Some(group) = groups.iter_mut().find(|g| g.label == kind_group(code)) else {
            continue;
        };
        group.items.push(ObjItem {
            href: format!(
                "/catalog/object?schema={}&kind={code}&name={}{}",
                url_arg(&schema),
                url_arg(&object.name),
                profile_arg(profile.as_deref())
            ),
            kind: code,
            name: object.name,
        });
    }
    groups.retain(|g| !g.items.is_empty());
    tree_response(ObjectTreeTemplate { groups, truncated })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectQuery {
    schema: String,
    kind: String,
    name: String,
    profile: Option<String>,
}

#[derive(Template)]
#[template(path = "components/object_page.html")]
struct ObjectPageTemplate {
    schema: String,
    name: String,
    kind: &'static str,
    definition: String,
}

/// One metadata object: its definition text, shown as inert text and never executable.
pub async fn object(
    State(state): State<AppState>,
    auth: Auth,
    Query(query): Query<ObjectQuery>,
) -> Result<Response, AppError> {
    let schema = checked_query_name(query.schema)?;
    let name = query.name;
    if name.is_empty() || name.len() > 4096 || name.chars().any(char::is_control) {
        return Err(AppError::new(ErrorKind::InvalidInput));
    }
    let kind = [
        CatalogObjectKind::Function,
        CatalogObjectKind::Procedure,
        CatalogObjectKind::Sequence,
        CatalogObjectKind::UserType,
        CatalogObjectKind::Trigger,
    ]
    .into_iter()
    .find(|kind| kind.code() == query.kind)
    .ok_or(AppError::new(ErrorKind::InvalidInput))?;
    let profile = checked_profile(query.profile)?;
    let pid = state.effective_profile(profile.as_deref());
    if !auth.0.allows_wide(Action::View, &pid, Some(&schema)) {
        auth.denied(&state, Action::View, &format!("{pid}/{schema} (object)"))
            .await;
        return Err(AppError::new(ErrorKind::Forbidden));
    }
    let found = catalog(&state, profile.as_deref())?
        .describe_object(&schema, kind, &name)
        .await
        .map_err(err)?
        .ok_or(AppError::new(ErrorKind::InvalidInput))?;
    tree_response(ObjectPageTemplate {
        schema,
        name: found.name,
        kind: kind.code(),
        definition: match found.definition {
            Availability::Available(text) => text,
            Availability::Unavailable => "Definition unavailable.".into(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_and_duplicate_navigation_parameters() {
        for q in [
            "schema=",
            "schema=public&schema=private",
            "schema=public&host=evil",
            "schema=public&relation=t&relation=t",
            "schema=%00",
        ] {
            assert!(params(Some(q.into()), false).is_err());
        }
        assert!(params(Some("schema=Mixed+Case".into()), false).is_ok());
        assert!(relation(Some("schema=public&relation=Mixed%20Name".into())).is_ok());
    }
    #[test]
    fn catalog_content_is_html_escaped() {
        let html = CatalogTemplate {
            title: "Test".into(),
            rows: vec![row("<img src=x onerror=alert(1)>", "value <script>", "")],
            truncated: false,
            note: "",
            relation: None,
            data_active: false,
            structure_active: false,
            indexes_active: false,
        }
        .render()
        .unwrap();
        assert!(!html.contains("<script>"));
        assert!(!html.contains("<img src=x"));
        assert!(html.contains("script"));
    }
    #[test]
    fn encodes_identifier_links_without_sql_or_secrets() {
        let id = RelationId {
            namespace: "A & B".into(),
            name: "x/y?".into(),
        };
        assert_eq!(
            relation_url("structure", &id, None),
            "/catalog/structure?schema=A+%26+B&relation=x%2Fy%3F"
        );
    }

    #[tokio::test]
    async fn typed_queries_reject_duplicates_unknown_fields_and_bad_names() {
        use axum::extract::FromRequestParts;
        use axum::{
            body::Body,
            http::{Request, StatusCode},
        };

        async fn parses<T>(uri: &str) -> Result<T, StatusCode>
        where
            T: serde::de::DeserializeOwned,
        {
            let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
            let (mut parts, _) = request.into_parts();
            Query::<T>::from_request_parts(&mut parts, &())
                .await
                .map(|Query(value)| value)
                .map_err(|rejection| rejection.status())
        }

        assert!(
            parses::<SchemaQuery>("/catalog/relations?schema=public&schema=other")
                .await
                .is_err()
        );
        assert!(
            parses::<SchemaQuery>("/catalog/relations?schema=public&url=http%3A%2F%2Fevil")
                .await
                .is_err()
        );
        let bad: RelationQuery = parses("/catalog/structure?schema=public&relation=%00")
            .await
            .unwrap();
        assert!(checked_query_name(bad.relation).is_err());
    }
    #[test]
    fn row_estimates_and_sizes_are_short_and_honest() {
        assert_eq!(abbrev_count(0), "~0");
        assert_eq!(abbrev_count(9), "~9");
        assert_eq!(abbrev_count(1_000), "~1K");
        assert_eq!(abbrev_count(593_500), "~593.5K");
        assert_eq!(abbrev_count(2_100_000), "~2.1M");
        assert_eq!(abbrev_count(-5), "~0");
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(80_500_000), "76.8 MB");
    }
}
