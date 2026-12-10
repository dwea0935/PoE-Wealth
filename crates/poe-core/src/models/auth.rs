use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

/// Persisted GGG OAuth 2.1 token bundle stored atomically with `0o600` owner-only permissions.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthTokenBundle {
    pub client_id: String,
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    pub expires_at: DateTime<Utc>,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub account_name: String,
    #[serde(default)]
    pub account_uuid: String,
}

impl OAuthTokenBundle {
    pub fn is_access_valid(&self) -> bool {
        !self.access_token.trim().is_empty()
            && self.expires_at > Utc::now() + Duration::seconds(60)
    }

    pub fn can_refresh(&self) -> bool {
        !self.refresh_token.trim().is_empty() && !self.client_id.trim().is_empty()
    }
}
