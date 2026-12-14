use std::fs;
use std::path::PathBuf;

pub struct PluginManager {
    plugins_dir: PathBuf,
}

impl PluginManager {
    pub fn new(plugins_dir: impl Into<PathBuf>) -> anyhow::Result<Self> {
        let plugins_dir = plugins_dir.into();
        if !plugins_dir.exists() {
            fs::create_dir_all(&plugins_dir)?;
        }
        Ok(Self { plugins_dir })
    }

    pub fn install_or_update(&self, name: &str, wasm_bytes: &[u8]) -> anyhow::Result<()> {
        let plugin_path = self.plugins_dir.join(format!("{name}.wasm"));
        let backup_path = self.plugins_dir.join(format!("{name}.wasm.bak"));

        if plugin_path.exists() {
            fs::rename(&plugin_path, &backup_path)?;
        }

        if let Err(e) = fs::write(&plugin_path, wasm_bytes) {
            // Rollback on write failure
            if backup_path.exists() {
                let _ = fs::rename(&backup_path, &plugin_path);
            }
            return Err(e.into());
        }

        Ok(())
    }

    pub fn rollback(&self, name: &str) -> anyhow::Result<()> {
        let plugin_path = self.plugins_dir.join(format!("{name}.wasm"));
        let backup_path = self.plugins_dir.join(format!("{name}.wasm.bak"));

        if !backup_path.exists() {
            return Err(anyhow::anyhow!("No backup available for rollback"));
        }

        fs::rename(&backup_path, &plugin_path)?;
        Ok(())
    }
}
