use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub name: String,
    pub version: String,
    pub sdk_version: String,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Capabilities {
    #[serde(default)]
    pub http: bool,
    #[serde(default)]
    pub js: bool,
}

impl PluginManifest {
    pub fn parse(content: &str) -> anyhow::Result<Self> {
        let manifest: Self = toml::from_str(content)?;
        Ok(manifest)
    }

    pub fn is_compatible(&self) -> bool {
        // Ex: só suporta sdk_version 1.x
        self.sdk_version.starts_with("1.")
    }
}
