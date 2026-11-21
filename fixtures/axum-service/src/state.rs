use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::models::{CreateTodo, ListQuery, Todo, UpdateTodo};

/// Shared application state: an in-memory todo store.
#[derive(Clone, Default)]
pub struct AppState {
    todos: Arc<RwLock<HashMap<Uuid, Todo>>>,
}

impl AppState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn list(&self, q: &ListQuery) -> Vec<Todo> {
        let todos = self.todos.read().unwrap();
        let mut out: Vec<Todo> = todos
            .values()
            .filter(|t| q.done.is_none_or(|d| t.done == d))
            .filter(|t| q.tag.as_ref().is_none_or(|tag| t.tags.contains(tag)))
            .cloned()
            .collect();
        out.sort_by(|a, b| a.title.cmp(&b.title));
        out.truncate(q.limit.unwrap_or(100));
        out
    }

    pub fn get(&self, id: Uuid) -> AppResult<Todo> {
        self.todos.read().unwrap().get(&id).cloned().ok_or(AppError::NotFound(id))
    }

    pub fn create(&self, input: CreateTodo) -> AppResult<Todo> {
        if input.title.trim().is_empty() {
            return Err(AppError::Invalid("title must not be empty".into()));
        }
        let todo = Todo { id: Uuid::new_v4(), title: input.title, done: false, tags: input.tags };
        self.todos.write().unwrap().insert(todo.id, todo.clone());
        Ok(todo)
    }

    pub fn update(&self, id: Uuid, input: UpdateTodo) -> AppResult<Todo> {
        let mut todos = self.todos.write().unwrap();
        let todo = todos.get_mut(&id).ok_or(AppError::NotFound(id))?;
        if let Some(title) = input.title {
            todo.title = title;
        }
        if let Some(done) = input.done {
            todo.done = done;
        }
        Ok(todo.clone())
    }

    pub fn delete(&self, id: Uuid) -> AppResult<()> {
        self.todos.write().unwrap().remove(&id).map(|_| ()).ok_or(AppError::NotFound(id))
    }
}
