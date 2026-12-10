//! Gaggle - Agent-to-Agent 商业平台
//!
//! MVP实现：消费者Agent与服务商Agent的接入、Negotiation Space拉起、多轮谈判

use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use gaggle::agents::AgentRegistry;
use gaggle::api::rest::AppState;
use gaggle::api::routes::create_router;
use gaggle::config::Config;
use gaggle::discovery::DiscoveryStore;
use gaggle::feed::{EventStore, PostStore};
use gaggle::negotiation::SpaceManager;
use gaggle::reputation::ReputationStore;
use gaggle::social::ConnectionStore;
use gaggle::users::UserStore;

use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // 初始化日志
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info,gaggle=debug".to_string()),
        ))
        .with(tracing_subscriber::fmt::layer())
        .init();

    tracing::info!("Starting Gaggle Server...");

    // 加载配置
    let config = Config::from_env();
    tracing::info!("Config loaded: {}:{}", config.host, config.port);

    // 创建共享数据库连接池
    let db_pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&config.database_url)
        .await?;
    tracing::info!("Database pool connected");

    // 初始化Agent注册表
    let registry = AgentRegistry::new(&config.database_url).await?;
    let registry = Arc::new(registry);
    tracing::info!("Agent registry initialized");

    // 初始化用户存储
    let user_store = UserStore::new(&config.database_url).await?;
    let user_store = Arc::new(user_store);
    tracing::info!("User store initialized");

    // 初始化Space管理器（使用共享连接池，含 schema 自举）
    let space_manager = SpaceManager::new(db_pool).await?;
    let space_manager = Arc::new(space_manager);
    tracing::info!("Space manager initialized");

    // 初始化 Discovery Store
    let discovery_store = DiscoveryStore::new(&config.database_url).await?;
    let discovery_store = Arc::new(discovery_store);
    tracing::info!("Discovery store initialized");

    // 初始化 Reputation Store
    let reputation_store = ReputationStore::new(&config.database_url).await?;
    let reputation_store = Arc::new(reputation_store);
    tracing::info!("Reputation store initialized");

    // 初始化联系人关系存储
    let connections = ConnectionStore::new(&config.database_url).await?;
    let connections = Arc::new(connections);
    tracing::info!("Connection store initialized");

    // 初始化帖子存储
    let posts = PostStore::new(&config.database_url).await?;
    let posts = Arc::new(posts);
    tracing::info!("Post store initialized");

    // 初始化公开连接事件存储
    let events = EventStore::new(&config.database_url).await?;
    let events = Arc::new(events);
    tracing::info!("Event store initialized");

    // 创建应用状态
    let state = AppState {
        registry,
        space_manager,
        user_store,
        discovery_store,
        reputation_store,
        online_agents: Arc::new(RwLock::new(HashMap::new())),
        connections,
        posts,
        events,
    };

    // 创建Router
    let app = create_router(state);

    // 启动服务器
    let addr = config.server_addr();
    tracing::info!("Gaggle server listening on {}", addr);

    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}
