//! HTML endpoints: full pages and reusable fragments rendered by Askama.

pub mod auth;
pub mod catalog;
pub mod connections;
pub mod export;
pub mod lookup;
pub mod objects;
pub mod rows;
pub mod sql;

use askama::Template;
use axum::{
    extract::State,
    http::{HeaderValue, header},
    response::{Html, IntoResponse, Response},
};

use crate::{error::AppError, state::AppState};

/// What the page shell needs to know about the caller. Display and capability hints
/// only: every route still authorizes on the server.
pub struct Shell {
    pub login: String,
    pub role: &'static str,
    /// Trusted local mode: no administrator exists yet, so there is no session.
    pub local: bool,
    pub admin: bool,
    /// The SQL workspace is enabled by the operator and the caller is signed in.
    pub sql: bool,
}

impl Shell {
    pub fn new(state: &AppState, principal: &crate::auth::Principal) -> Self {
        let local = principal.is_open() || state.local_mode();
        Self {
            login: principal.login().to_string(),
            role: if principal.login() == "public" {
                "public"
            } else if local {
                "local"
            } else if principal.is_admin() {
                "admin"
            } else {
                "member"
            },
            local,
            admin: principal.is_admin(),
            sql: state.sql_settings().enabled
                && !principal.is_open()
                && state.profiles().iter().any(|profile| {
                    principal.allows_wide(crate::auth::Action::Sql, &profile.id, None)
                }),
        }
    }
}

#[derive(Template)]
#[template(path = "pages/explorer.html")]
struct ExplorerTemplate {
    title: &'static str,
    csrf: String,
    preference_scope: String,
    default_profile: String,
    shell: Shell,
}

#[derive(Template)]
#[template(path = "components/status.html")]
struct StatusTemplate {
    heading: &'static str,
    detail: &'static str,
}

/// Template failures are classified but never exposed to the browser as raw
/// rendering errors, which may contain database-sourced values in future.
fn html<T: Template>(view: T) -> Result<Html<String>, AppError> {
    view.render().map(Html).map_err(|_| AppError::template())
}

pub async fn explorer(
    State(state): State<AppState>,
    auth: auth::Auth,
) -> Result<Response, AppError> {
    let shell = Shell::new(&state, &auth.0);
    let mut response = html(ExplorerTemplate {
        title: "CuaDB · Database explorer",
        csrf: auth.0.csrf().to_string(),
        preference_scope: auth.0.user_id().map_or_else(
            || {
                if auth.0.is_public_connection_manager() {
                    "public".into()
                } else {
                    "local".into()
                }
            },
            |user_id| format!("account-{user_id}"),
        ),
        default_profile: state
            .default_profile_id()
            .filter(|id| auth.0.can_see_profile(id))
            .unwrap_or_default(),
        shell,
    })?
    .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// Small, independently requested fragment proving HTMX wiring works.
pub async fn status() -> Result<Html<String>, AppError> {
    html(StatusTemplate {
        heading: "App shell ready",
        detail: "The server is responding. Read-only catalog inspection is available when connected.",
    })
}

/// Liveness only: never wait for the database or issue a SQL query here.
pub async fn health() -> &'static str {
    "ok"
}

#[derive(Template)]
#[template(path = "components/connection_status.html")]
struct ConnectionStatusTemplate {
    label: &'static str,
    detail: String,
    ready: bool,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusQuery {
    profile: Option<String>,
    details: Option<bool>,
}

/// Database status stays separate from /health and never renders credentials.
/// Failed probes are cached briefly, so repeated HTMX requests are inexpensive.
pub async fn connection_status(
    State(state): State<AppState>,
    auth: auth::Auth,
    axum::extract::Query(query): axum::extract::Query<StatusQuery>,
) -> Result<Response, AppError> {
    let profile = crate::state::checked_profile(query.profile)?;
    let profile = profile.as_deref();
    if state.is_configured() {
        let pid = state.effective_profile(profile);
        auth.authorize(
            &state,
            crate::auth::Action::View,
            &crate::auth::Resource::profile(&pid),
        )
        .await?;
    }
    // No profile named: the default profile, or "not configured" with no database.
    let snapshot = match profile {
        None => state.connection_snapshot().await,
        Some(_) => state
            .profile_snapshot(profile)
            .await
            .ok_or(AppError::new(crate::error::ErrorKind::UnknownProfile))?,
    };
    let detected_engine = state.profile_engine(profile).await;
    let view = ConnectionStatusTemplate {
        label: snapshot.label(),
        detail: snapshot.detail(detected_engine),
        ready: snapshot.is_ready(),
    };
    let mut response = html(view)?.into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

struct ProfileRow {
    managed: bool,
    id: String,
    database: String,
    /// `read`, `write` (may edit) or `full` (may also run SQL).
    access: &'static str,
    label: String,
    engine: &'static str,
    state: &'static str,
    ready: bool,
    selected: bool,
}

#[derive(Template)]
#[template(path = "components/profile_list.html")]
struct ProfileListTemplate {
    profiles: Vec<ProfileRow>,
}

/// Trusted profiles configured on the server: ids, labels, engine family and
/// connection state. Never URLs, hosts, users or paths. The id is the only
/// thing the browser may send back (`profile=<id>`).
pub async fn connection_profiles(
    State(state): State<AppState>,
    auth: auth::Auth,
    axum::extract::Query(query): axum::extract::Query<StatusQuery>,
) -> Result<Response, AppError> {
    let chosen = crate::state::checked_profile(query.profile)?;
    let chosen_base = chosen
        .as_deref()
        .map(|id| id.split('~').next().unwrap_or(id));
    // Profiles the user has no grant for are not even listed.
    let infos: Vec<_> = state
        .profiles()
        .into_iter()
        .filter(|info| auth.0.can_see_profile(&info.id))
        .collect();
    if let Some(id) = chosen_base
        && !infos.iter().any(|info| info.id == id)
    {
        return Err(AppError::new(crate::error::ErrorKind::UnknownProfile));
    }
    let mut profiles = Vec::new();
    for info in infos {
        let selected = match chosen_base {
            Some(id) => id == info.id,
            None => info.is_default,
        };
        let snapshot = if selected && query.details.unwrap_or(false) {
            tokio::time::timeout(
                std::time::Duration::from_millis(1200),
                state.profile_snapshot(chosen.as_deref().or(Some(&info.id))),
            )
            .await
            .ok()
            .flatten()
        } else {
            None
        };
        let access =
            if auth.0.allows_wide(crate::auth::Action::Sql, &info.id, None) && !auth.0.is_open() {
                "full"
            } else if auth
                .0
                .allows_wide(crate::auth::Action::Edit, &info.id, None)
                && !auth.0.is_open()
            {
                "write"
            } else {
                "read"
            };
        profiles.push(ProfileRow {
            managed: info.managed,
            access,
            database: info.database,
            id: info.id,
            label: info.label,
            engine: info.engine,
            state: snapshot.map_or("Status not checked", |snapshot| snapshot.label()),
            ready: snapshot.is_some_and(|snapshot| snapshot.is_ready()),
            selected,
        });
    }
    let mut response = html(ProfileListTemplate { profiles })?.into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

struct DatabaseRow {
    name: String,
    current: bool,
    size: String,
}

#[derive(Template)]
#[template(path = "components/database_list.html")]
struct DatabaseListTemplate {
    databases: Vec<DatabaseRow>,
    base: String,
    can_manage: bool,
}

fn database_switch_allowed(auth: &auth::Auth, base: &str) -> bool {
    // Relation-scoped grants name tables, not databases, so only whole-connection access
    // (or the trusted local session) may move to another database of the server.
    auth.0.is_open() || auth.0.allows_wide(crate::auth::Action::View, base, None)
}

/// GET /connection/databases: databases of the selected connection's server.
pub async fn connection_databases(
    State(state): State<AppState>,
    auth: auth::Auth,
    axum::extract::Query(query): axum::extract::Query<StatusQuery>,
) -> Result<Response, AppError> {
    let requested = crate::state::checked_profile(query.profile)?;
    let base = state.effective_profile(requested.as_deref());
    if !database_switch_allowed(&auth, &base) {
        return Err(AppError::new(crate::error::ErrorKind::Forbidden));
    }
    let current = match requested.as_deref().and_then(crate::state::derived_parts) {
        Some((_, database)) => database,
        None => state
            .profiles()
            .into_iter()
            .find(|p| p.id == base)
            .map(|p| p.database)
            .unwrap_or_default(),
    };
    let names = state
        .databases_of(&base)
        .await
        .map_err(|_| AppError::new(crate::error::ErrorKind::InvalidInput))?;
    let sizes = if query.details.unwrap_or(false) {
        state.database_sizes_of(&base).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    let databases = names
        .into_iter()
        .map(|name| DatabaseRow {
            current: name == current,
            size: sizes
                .iter()
                .find(|(database, _)| database == &name)
                .map(|(_, bytes)| database_size_label(*bytes))
                .unwrap_or_default(),
            name,
        })
        .collect();
    let can_manage = auth.0.allows_wide(crate::auth::Action::Sql, &base, None)
        && state
            .profile_engine(Some(&base))
            .await
            .is_some_and(|engine| engine == crate::db::types::Engine::PostgreSql);
    let mut response = html(DatabaseListTemplate {
        databases,
        base,
        can_manage,
    })?
    .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

fn database_size_label(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    format!("{size:.1} {}", UNITS[unit])
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UseDatabaseForm {
    profile: Option<String>,
    database: String,
    #[serde(default)]
    csrf: String,
}

/// POST /connection/use: switch to another database of the same server.
pub async fn connection_use(
    State(state): State<AppState>,
    auth: auth::Auth,
    axum::Form(form): axum::Form<UseDatabaseForm>,
) -> Result<Response, AppError> {
    let _ = &form.csrf;
    let requested = crate::state::checked_profile(form.profile)?;
    let base = state.effective_profile(requested.as_deref());
    if !database_switch_allowed(&auth, &base) {
        auth.denied(
            &state,
            crate::auth::Action::View,
            &format!("{base} (database switch)"),
        )
        .await;
        return Err(AppError::new(crate::error::ErrorKind::Forbidden));
    }
    if form.database.is_empty()
        || form.database.len() > 63
        || form.database.chars().any(char::is_control)
    {
        return Err(AppError::new(crate::error::ErrorKind::InvalidInput));
    }
    let id = state
        .use_database(&base, &form.database)
        .await
        .map_err(|error| {
            AppError::new(match error {
                crate::state::ManageError::Unknown => crate::error::ErrorKind::UnknownProfile,
                crate::state::ManageError::Unavailable => {
                    crate::error::ErrorKind::DatabaseUnavailable
                }
                _ => crate::error::ErrorKind::InvalidInput,
            })
        })?;
    if !state
        .profile_snapshot(Some(&id))
        .await
        .is_some_and(|snapshot| snapshot.is_ready())
    {
        return Err(AppError::new(crate::error::ErrorKind::DatabaseUnavailable));
    }
    crate::auth::audit_profile_access(&state, &auth.0, &base).await;
    let body = format!(
        "<span id=\"use-result\" data-derived=\"{}\" data-db=\"{}\"></span>",
        id,
        form.database
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;")
    );
    let mut response = Html(body).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}
