use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    env,
    fs::{self, File},
    io::Write,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct State {
    pub filter: String,
    pub active_id: Option<u64>,
    pub next_id: u64,
    pub subscriptions: Vec<Subscription>,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Subscription {
    pub id: u64,
    pub url: String,
    pub applied_filter: String,
    pub selected: Option<String>,
}
impl State {
    pub fn active(&self) -> Result<u64> {
        self.active_id
            .context("add a subscription with pctl sub add or pick one with pctl sub use")
    }
    pub fn index(&self, id: u64) -> Result<usize> {
        self.subscriptions
            .iter()
            .position(|s| s.id == id)
            .context("no such subscription id")
    }
    pub fn current(&self) -> Result<&Subscription> {
        Ok(&self.subscriptions[self.index(self.active()?)?])
    }
}

pub struct Paths {
    pub dir: PathBuf,
    pub bin: PathBuf,
    pub socket: PathBuf,
}
impl Paths {
    pub fn new() -> Result<Self> {
        let home = PathBuf::from(env::var_os("HOME").context("HOME is not set")?);
        ensure!(home.is_absolute(), "HOME must be an absolute path");
        let dir = home.join(".config/pctl");
        private_dir(&dir)?;
        let run = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("pctl"))
            .unwrap_or_else(|| dir.clone());
        private_dir(&run)?;
        Ok(Self {
            dir,
            bin: home.join(".local/bin"),
            socket: run.join("mihomo.sock"),
        })
    }
    pub fn core(&self) -> PathBuf {
        self.bin.join("mihomo")
    }
    pub fn config(&self) -> PathBuf {
        self.dir.join("mihomo.yaml")
    }
    pub fn db(&self) -> PathBuf {
        self.dir.join("country.mmdb")
    }
    pub fn cache(&self, id: u64) -> PathBuf {
        self.dir.join(format!("subscriptions/{id}.yaml"))
    }
    pub fn lock(&self) -> Result<File> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join("lock"))?;
        lock.try_lock()
            .context("another pctl command is running, try again shortly")?;
        Ok(lock)
    }
    pub fn load(&self) -> Result<State> {
        match fs::read_to_string(self.dir.join("config.toml")) {
            Ok(text) => {
                toml::from_str(&text).map_err(|_| anyhow::anyhow!("cannot parse config.toml"))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save(&self, s: &State) -> Result<()> {
        atomic(
            &self.dir.join("config.toml"),
            toml::to_string(s)?.as_bytes(),
        )
    }
}
pub fn private_dir(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}
pub fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().context("invalid file path")?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

// A failed multi-file change restores prior contents in reverse order.
#[derive(Default)]
pub struct Changes(Vec<(PathBuf, Option<Vec<u8>>)>);
impl Changes {
    pub fn write(&mut self, path: PathBuf, bytes: Option<&[u8]>) -> Result<()> {
        let previous = match fs::read(&path) {
            Ok(v) => Some(v),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        if let Some(data) = bytes {
            atomic(&path, data)?
        } else if previous.is_some() {
            fs::remove_file(&path)?
        }
        self.0.push((path, previous));
        Ok(())
    }
    pub fn restore(self) -> Result<()> {
        let mut error = None;
        for (path, old) in self.0.into_iter().rev() {
            let result = match old {
                Some(data) => atomic(&path, &data),
                None => fs::remove_file(path).map_err(Into::into),
            };
            if let Err(e) = result {
                error = Some(e)
            }
        }
        error.map_or(Ok(()), Err)
    }
}
