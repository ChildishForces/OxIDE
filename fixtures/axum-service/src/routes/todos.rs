use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use uuid::Uuid;

use crate::error::AppResult;
use crate::models::{CreateTodo, ListQuery, Todo, UpdateTodo};
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", get(fetch).patch(update).delete(remove))
}

async fn list(State(state): State<AppState>, Query(q): Query<ListQuery>) -> Json<Vec<Todo>> {
    Json(state.list(&q))
}

async fn fetch(State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<Json<Todo>> {
    state.get(id).map(Json)
}

async fn create(
    State(state): State<AppState>,
    Json(input): Json<CreateTodo>,
) -> AppResult<(StatusCode, Json<Todo>)> {
    let todo = state.create(input)?;
    Ok((StatusCode::CREATED, Json(todo)))
}

async fn update(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateTodo>,
) -> AppResult<Json<Todo>> {
    state.update(id, input).map(Json)
}

async fn remove(State(state): State<AppState>, Path(id): Path<Uuid>) -> AppResult<StatusCode> {
    state.delete(id)?;
    Ok(StatusCode::NO_CONTENT)
}
