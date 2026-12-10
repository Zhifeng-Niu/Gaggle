//! 供需帖子：自由发布（公开流或任意 Space），聚合阅读

pub mod store;
pub mod types;

pub use store::PostStore;
pub use types::{is_visible_to, Post, PostKind, PostView};
