use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub server_name: String,
    pub game_host: String,
    pub panel_host: String,
    pub vps_ip: String,
    pub bind_address: String,
    pub port: u16,
    pub world_file: String,
    pub world_name: String,
    pub world_seed: String,
    pub max_players: u32,
    pub tick_rate: u32,
    pub autosave: u32,
    pub view_distance: u32,
    pub whitelist: bool,
    pub password: String,
    pub game_mode: String,
    pub auto_restart: bool,
    pub extra_args: String,
    pub install_dir: String,
    pub custom_binary: String,
    pub github_repo: String,
    pub github_branch: String,
    pub github_token: String,
    pub installed_commit: String,
    pub installed_manifest_hash: String,
    pub auto_sync: bool,
    pub auto_update_app: bool,
    pub json_telemetry_flag: bool,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            server_name: "Ashen Wilds Server".to_string(),
            game_host: String::new(),
            panel_host: String::new(),
            vps_ip: String::new(),
            bind_address: "0.0.0.0".to_string(),
            port: 27186,
            world_file: "worlds/server.world".to_string(),
            world_name: "Ashen Wilds World".to_string(),
            world_seed: String::new(),
            max_players: 20,
            tick_rate: 20,
            autosave: 30,
            view_distance: 16,
            whitelist: false,
            password: String::new(),
            game_mode: "creative".to_string(),
            auto_restart: false,
            extra_args: String::new(),
            install_dir: "server-runtime".to_string(),
            custom_binary: String::new(),
            github_repo: crate::github::PUBLIC_REPO.to_string(),
            github_branch: "main".to_string(),
            github_token: String::new(),
            installed_commit: String::new(),
            installed_manifest_hash: String::new(),
            auto_sync: true,
            auto_update_app: true,
            json_telemetry_flag: true,
        }
    }
}

impl LauncherConfig {
    pub fn normalize_hosts(&mut self) -> Result<()> {
        for host in [&mut self.game_host, &mut self.panel_host] {
            *host = host.trim().to_ascii_lowercase();
            if host.is_empty() { continue; }
            let labels = host.split('.');
            let suffix = labels.clone().last().unwrap_or_default();
            if host.len() > 253 || !host.contains('.') || suffix.len() < 2 ||
               !suffix.bytes().all(|c| c.is_ascii_alphabetic()) ||
               labels.into_iter().any(|label| label.is_empty() || label.len()>63 ||
                   label.starts_with('-') || label.ends_with('-') ||
                   !label.bytes().all(|c| c.is_ascii_alphanumeric() || c==b'-')) {
                anyhow::bail!("Use a domain name without a protocol, path or port.");
            }
        }
        if !self.game_host.is_empty() && self.game_host==self.panel_host {
            anyhow::bail!("Choose different names for the game and panel.");
        }
        self.vps_ip = self.vps_ip.trim().to_owned();
        if !self.vps_ip.is_empty() {
            let ip = self.vps_ip.parse::<std::net::IpAddr>()
                .map_err(|_|anyhow::anyhow!("Enter the IPv4 or IPv6 address of the VPS."))?;
            if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
                anyhow::bail!("Enter a routable VPS address.");
            }
            self.vps_ip = ip.to_string();
        }
        Ok(())
    }

    pub fn masked(mut self) -> Self {
        for field in [&mut self.github_token, &mut self.password] {
            if !field.is_empty() { *field = "********".into(); }
        }
        self
    }

    pub fn config_path(data_dir: &Path) -> PathBuf {
        data_dir.join("launcher.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        let path = Self::config_path(data_dir);
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<Self>(&raw) {
                if (cfg.github_repo.eq_ignore_ascii_case("foxstudio-201/AshenWilds") && matches!(cfg.github_branch.as_str(),"server-dist"|"main")) || (cfg.github_repo.eq_ignore_ascii_case(crate::github::PUBLIC_REPO) && cfg.github_branch=="server-dist") {
                    cfg.github_repo = crate::github::PUBLIC_REPO.into();
                    cfg.github_branch = "main".into();
                    cfg.github_token.clear();
                }
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        fs::create_dir_all(data_dir)?;
        let path = Self::config_path(data_dir);
        let body = serde_json::to_string_pretty(self)?;
        let mut file = tempfile::NamedTempFile::new_in(data_dir)?;
        std::io::Write::write_all(&mut file,body.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    pub fn resolve_install_dir(&self, data_dir: &Path) -> PathBuf {
        let p = PathBuf::from(&self.install_dir);
        if p.is_absolute() {
            p
        } else {
            data_dir.join(p)
        }
    }

    pub fn resolve_binary(&self, data_dir: &Path) -> PathBuf {
        if !self.custom_binary.trim().is_empty() {
            let p = PathBuf::from(self.custom_binary.trim());
            if p.is_absolute() {
                return p;
            }
            return data_dir.join(p);
        }
        let dir = self.resolve_install_dir(data_dir);
        let exe_name = if cfg!(windows) {
            "AshenWildsServer.exe"
        } else {
            "AshenWildsServer"
        };
        let candidates = [
            dir.join(exe_name),
            dir.join("bin").join(exe_name),
            dir.join("Release").join(exe_name),
            dir.join("server").join(exe_name),
        ];
        for c in &candidates {
            if c.exists() {
                return c.clone();
            }
        }
        dir.join(exe_name)
    }
}

#[cfg(test)]
mod network_tests {
    use super::*;

    #[test]
    fn domains_and_addresses() {
        let mut cfg: LauncherConfig = serde_json::from_str(r#"{"server_name":"Legacy"}"#).unwrap();
        assert!(cfg.normalize_hosts().is_ok());
        cfg.game_host=" Play.Example.org ".into();
        cfg.panel_host="panel.example.org".into();
        cfg.vps_ip="2001:db8::7".into();
        cfg.normalize_hosts().unwrap();
        assert_eq!(cfg.game_host,"play.example.org");
        for bad in ["play.example.org","https://a.com","a..net","a.org:443","-a.com","example.org;id","127.0.0.1"] {
            cfg.panel_host=bad.into();
            assert!(cfg.normalize_hosts().is_err());
        }
        cfg.panel_host="panel.example.org".into();
        for bad in ["127.0.0.1","::","bad","0.0.0.0","198.51.100.3;id"] {
            cfg.vps_ip=bad.into();
            assert!(cfg.normalize_hosts().is_err());
        }
        cfg.vps_ip="198.51.100.3".into();
        cfg.normalize_hosts().unwrap();
        let dir=tempfile::tempdir().unwrap();
        cfg.save(dir.path()).unwrap();
        let saved=LauncherConfig::load(dir.path());
        assert_eq!(saved.vps_ip,cfg.vps_ip);
        assert_eq!(saved.game_host,cfg.game_host);
        assert_eq!(saved.panel_host,cfg.panel_host);
    }
}
