//! Versioned, signed release manifest schema (v1).
//!
//! ```json
//! {
//!   "schema": 1,
//!   "product": "qr-bridge",
//!   "channel": "stable",
//!   "version": "1.2.0",
//!   "published": "2026-12-01T00:00:00Z",
//!   "expires": "2027-06-01T00:00:00Z",
//!   "release_page": "https://github.com/OWNER/REPO/releases/tag/v1.2.0",
//!   "artifacts": [{"name": "...", "url": "https://github.com/OWNER/REPO/releases/download/v1.2.0/...", "sha256": "<64 hex>"}],
//!   "key_transitions": []
//! }
//! ```
//! Unknown fields are rejected everywhere.

use ed25519_dalek::VerifyingKey;
use serde::{Deserialize, Serialize};

pub const MANIFEST_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub product: String,
    pub channel: String,
    pub version: String,
    pub published: String,
    pub expires: String,
    pub release_page: String,
    pub artifacts: Vec<Artifact>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_transitions: Vec<KeyTransition>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub name: String,
    pub url: String,
    pub sha256: String,
}

/// "`old_key` authorizes `new_key`", signed by `old_key`. Hex-encoded fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyTransition {
    pub old_key: String,
    pub new_key: String,
    pub revoke_old: bool,
    pub signature: String,
}

/// Domain-separated bytes signed for a key transition.
pub fn transition_message(old: &VerifyingKey, new: &VerifyingKey, revoke_old: bool) -> Vec<u8> {
    format!(
        "qr-bridge-key-transition-v1\nold={}\nnew={}\nrevoke_old={}\n",
        super::encode_hex(old.as_bytes()),
        super::encode_hex(new.as_bytes()),
        revoke_old
    )
    .into_bytes()
}
