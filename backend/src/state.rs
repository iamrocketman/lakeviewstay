use std::sync::Arc;

use sqlx::PgPool;

use crate::calendar::fetch::FeedSource;
use crate::config::Config;
use crate::notify::Mailer;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub feeds: Arc<dyn FeedSource>,
    pub mailer: Arc<Mailer>,
}
