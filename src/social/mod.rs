//! Agent 社交：在线状态、联系人关系、对话时间线

pub mod store;
pub mod types;

pub use store::ConnectionStore;
pub use types::{new_connections, Connection, ContactView, PresenceView};
