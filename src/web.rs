use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::model::{Config, Export, Point, PointInput, Settings, normalize};
use crate::outstation::{add_point, remove_point, restart, write_point};
use crate::state::{App, Shared};

const INDEX: &str = include_str!("../static/index.html");

macro_rules! assets {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../static/", $path)))),*]
    };
}

const ASSETS: &[(&str, &str)] = assets![
    "css/base.css",
    "css/layout.css",
    "css/breakers.css",
    "css/points.css",
    "css/overlays.css",
    "js/main.js",
    "js/api.js",
    "js/store.js",
    "js/util.js",
    "js/icons.js",
    "js/actions.js",
    "js/interactions.js",
    "js/toolbar.js",
    "js/config-io.js",
    "js/sld-import.js",
    "js/render/index.js",
    "js/render/shared.js",
    "js/render/header.js",
    "js/render/breakers.js",
    "js/render/telesignals.js",
    "js/render/telemetries.js",
    "js/render/log.js",
    "js/dialogs/point-dialog.js",
    "js/dialogs/settings-dialog.js",
];
const TEMPLATE: &str = include_str!("../static/import-template.json");

struct ApiError(String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(json!({ "error": self.0 }))).into_response()
    }
}

type ApiResult = Result<Json<Value>, ApiError>;

pub fn router(shared: Shared) -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX) }))
        .route("/static/*path", get(asset))
        .route("/api/state", get(state))
        .route("/api/events", get(events))
        .route("/api/settings", post(settings))
        .route("/api/points", post(create))
        .route("/api/points/:id", put(update).delete(remove))
        .route("/api/points/:id/value", post(set_value))
        .route("/api/points/:id/flags", post(set_flags))
        .route("/api/log", delete(clear_log))
        .route("/api/config/export", get(export_config))
        .route("/api/config/import", post(import_config))
        .route("/api/config/template", get(import_template))
        .route("/api/tls/certificates", post(upload_tls))
        .route("/api/tls/generate", post(generate_tls))
        .with_state(shared)
}

async fn upload_tls(
    State(shared): State<Shared>,
    Json(upload): Json<crate::tls::Upload>,
) -> ApiResult {
    let dir = crate::tls::dir(&shared.lock().path);
    crate::tls::upload(dir, upload).await.map_err(ApiError)?;
    shared
        .lock()
        .log(true, "Sertifikat TLS diperbarui lewat upload");
    restart_if_tls(&shared).await
}

async fn generate_tls(State(shared): State<Shared>) -> ApiResult {
    let dir = crate::tls::dir(&shared.lock().path);
    crate::tls::regenerate(dir).await.map_err(ApiError)?;
    shared.lock().log(true, "Sertifikat uji TLS dibuat ulang");
    restart_if_tls(&shared).await
}

async fn restart_if_tls(shared: &Shared) -> ApiResult {
    if shared.lock().config.settings.tls {
        return apply_restart(shared).await;
    }
    Ok(Json(snapshot(&shared.lock())))
}

async fn asset(Path(path): Path<String>) -> Response {
    let Some((_, body)) = ASSETS.iter().find(|(name, _)| *name == path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else {
        "text/javascript; charset=utf-8"
    };
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        *body,
    )
        .into_response()
}

fn snapshot(app: &App) -> Value {
    let mut points = app.config.points.clone();
    points.sort_by_key(|p| (p.data.kind as u8, p.data.index));
    json!({
        "settings": app.config.settings,
        "points": points,
        "connected": app.connected,
        "running": app.runtime.is_some(),
        "error": app.error,
        "locked_port": app.locked_port,
        "log": app.log,
    })
}

async fn state(State(shared): State<Shared>) -> Json<Value> {
    Json(snapshot(&shared.lock()))
}

fn ensure_unique(app: &App, input: &PointInput, except: Option<u64>) -> Result<(), ApiError> {
    match app.config.conflict(input, except) {
        Some(conflict) => Err(ApiError(conflict)),
        None => Ok(()),
    }
}

fn sync_runtime(app: &App, old: Option<&Point>, new: Option<&Point>) {
    if let Some(rt) = &app.runtime {
        rt.outstation.transaction(|db| {
            if let Some(old) = old {
                remove_point(db, old.data.kind, old.data.index);
            }
            if let Some(new) = new {
                add_point(db, new);
                write_point(db, new);
            }
        });
    }
}

async fn create(State(shared): State<Shared>, Json(mut input): Json<PointInput>) -> ApiResult {
    input.validate().map_err(ApiError)?;
    let mut app = shared.lock();
    ensure_unique(&app, &input, None)?;
    let point = Point {
        id: app.config.next_id,
        data: input,
    };
    app.config.next_id += 1;
    sync_runtime(&app, None, Some(&point));
    app.log(
        true,
        format!(
            "Tambah {}[{}] \"{}\"",
            point.data.kind.label(),
            point.data.index,
            point.data.name
        ),
    );
    app.config.points.push(point);
    app.persist();
    Ok(Json(snapshot(&app)))
}

async fn update(
    State(shared): State<Shared>,
    Path(id): Path<u64>,
    Json(mut input): Json<PointInput>,
) -> ApiResult {
    input.validate().map_err(ApiError)?;
    let mut app = shared.lock();
    ensure_unique(&app, &input, Some(id))?;
    let position = app
        .config
        .points
        .iter()
        .position(|p| p.id == id)
        .ok_or(ApiError("point tidak ditemukan".into()))?;
    let old = app.config.points[position].clone();
    let new = Point { id, data: input };
    sync_runtime(&app, Some(&old), Some(&new));
    app.log(
        true,
        format!(
            "Ubah {}[{}] → {}[{}] \"{}\"",
            old.data.kind.label(),
            old.data.index,
            new.data.kind.label(),
            new.data.index,
            new.data.name
        ),
    );
    app.config.points[position] = new;
    app.persist();
    Ok(Json(snapshot(&app)))
}

async fn remove(State(shared): State<Shared>, Path(id): Path<u64>) -> ApiResult {
    let mut app = shared.lock();
    let position = app
        .config
        .points
        .iter()
        .position(|p| p.id == id)
        .ok_or(ApiError("point tidak ditemukan".into()))?;
    let old = app.config.points.remove(position);
    sync_runtime(&app, Some(&old), None);
    app.log(
        true,
        format!(
            "Hapus {}[{}] \"{}\"",
            old.data.kind.label(),
            old.data.index,
            old.data.name
        ),
    );
    app.persist();
    Ok(Json(snapshot(&app)))
}

#[derive(Deserialize)]
struct ValueInput {
    value: f64,
}

async fn set_value(
    State(shared): State<Shared>,
    Path(id): Path<u64>,
    Json(input): Json<ValueInput>,
) -> ApiResult {
    let mut app = shared.lock();
    let point = app
        .config
        .points
        .iter()
        .find(|p| p.id == id)
        .cloned()
        .ok_or(ApiError("point tidak ditemukan".into()))?;
    let value = normalize(point.data.kind, input.value).map_err(ApiError)?;
    app.set_value(point.data.kind, point.data.index, value);
    app.log(
        true,
        format!(
            "Manual {}[{}] = {value}",
            point.data.kind.label(),
            point.data.index
        ),
    );
    app.persist();
    Ok(Json(snapshot(&app)))
}

#[derive(Deserialize)]
struct FlagsInput {
    flags: u8,
}

async fn set_flags(
    State(shared): State<Shared>,
    Path(id): Path<u64>,
    Json(input): Json<FlagsInput>,
) -> ApiResult {
    let mut app = shared.lock();
    let point = app
        .config
        .points
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or(ApiError("point tidak ditemukan".into()))?;
    point.data.flags = input.flags;
    let point = point.clone();
    app.write(std::slice::from_ref(&point));
    app.log(
        true,
        format!(
            "Quality {}[{}] = 0x{:02X}",
            point.data.kind.label(),
            point.data.index,
            input.flags
        ),
    );
    app.persist();
    Ok(Json(snapshot(&app)))
}

async fn events(State(shared): State<Shared>) -> Response {
    let changes = shared.lock().changes.subscribe();
    let stream = futures_util::stream::unfold(
        (shared, changes, true),
        |(shared, mut changes, first)| async move {
            if !first {
                changes.changed().await.ok()?;
                tokio::time::sleep(Duration::from_millis(40)).await;
                changes.borrow_and_update();
            }
            let data = snapshot(&shared.lock()).to_string();
            Some((
                Ok::<_, Infallible>(Event::default().data(data)),
                (shared, changes, false),
            ))
        },
    );
    (
        [
            (header::CACHE_CONTROL, "no-cache"),
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        Sse::new(stream).keep_alive(KeepAlive::default()),
    )
        .into_response()
}

async fn clear_log(State(shared): State<Shared>) -> Json<Value> {
    let mut app = shared.lock();
    app.log.clear();
    app.touch();
    Json(snapshot(&app))
}

async fn settings(State(shared): State<Shared>, Json(mut input): Json<Settings>) -> ApiResult {
    input.validate().map_err(ApiError)?;
    {
        let mut app = shared.lock();
        if let Some(port) = app.locked_port {
            input.port = port;
        }
        app.config.settings = input;
        app.persist();
    }
    apply_restart(&shared).await
}

fn download(filename: &str, body: String) -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                "application/json; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        body,
    )
        .into_response()
}

async fn export_config(State(shared): State<Shared>) -> Result<Response, ApiError> {
    let export = shared.lock().config.export();
    let body = serde_json::to_string_pretty(&export).map_err(|e| ApiError(e.to_string()))?;
    Ok(download("simulator-rtu-dnp3.json", body + "\n"))
}

async fn import_template() -> Response {
    download(
        "template-import-simulator-rtu-dnp3.json",
        TEMPLATE.to_string(),
    )
}

async fn import_config(State(shared): State<Shared>, Json(input): Json<Export>) -> ApiResult {
    let mut config = Config::import(input).map_err(ApiError)?;
    {
        let mut app = shared.lock();
        if let Some(port) = app.locked_port {
            config.settings.port = port;
        }
        let count = config.points.len();
        app.config = config;
        app.persist();
        app.log(true, format!("Import konfigurasi: {count} point"));
    }
    apply_restart(&shared).await
}

async fn apply_restart(shared: &Shared) -> ApiResult {
    let result = restart(shared).await;
    let mut app = shared.lock();
    if let Err(err) = result {
        app.error = Some(err.clone());
        app.log(false, err.clone());
        return Err(ApiError(err));
    }
    Ok(Json(snapshot(&app)))
}
