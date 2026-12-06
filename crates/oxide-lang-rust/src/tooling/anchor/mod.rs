//! Anchor and Solana (S26, RustRover's Solana support): a profile active
//! in projects with an `Anchor.toml`, beside Rust's own. It brings
//! `Anchor.toml`'s completion and inspections (`anchor_toml.rs`), Sync
//! Anchor Keys without the tool (`keys.rs`), the Anchor run
//! configurations and a Surfpool localnet (`run.rs`, offered by the
//! language), and the Solana tool window (`window.rs`) over Solana's
//! JSON-RPC (`rpc.rs`).

pub mod anchor_toml;
pub mod keys;
pub mod rpc;
pub mod run;
pub mod window;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};
use oxide_workbench::profile::{BackgroundTask, Contributions, LanguageProfile, RunRequest};
use oxide_workbench::run_configs::Values;
use oxide_workbench::settings::{SettingDef, Settings};
use oxide_workbench::{Anchor, ToolWindow};

use window::{Ask, Model, Program, Shared};

pub const PAGE: &str = "Languages & Frameworks/Rust/Solana";
pub const NETWORKS: &str = "solana.networks";
pub const WALLET: &str = "solana.wallet";
pub const SYNC_KEYS: Action = Action::new("anchor.syncKeys");
pub const REFRESH: Action = Action::new("solana.refresh");

pub struct AnchorProfile;

impl LanguageProfile for AnchorProfile {
    fn id(&self) -> &'static str {
        "anchor"
    }

    fn name(&self) -> &'static str {
        "Anchor (Solana)"
    }

    fn detect(&self, root: &Path) -> bool {
        root.join("Anchor.toml").is_file()
    }

    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page(
                "profile-anchor",
                include_str!("../../../docs/profile-anchor.md"),
            )
            .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn activate(&self, root: &Path) -> Contributions {
        let shared = Rc::new(Shared::default());
        let s2 = shared.clone();
        Contributions {
            tool_windows: vec![ToolWindow {
                id: "solana".into(),
                title: "Solana".into(),
                anchor: Anchor::Right,
                icon: oxide_render::Icon::from_svg(include_bytes!("../../../icons/solana.svg")),
                stripe_label: "Solana".into(),
                keys: None,
                open: false,
                title_widget: None,
                title_accessory: None,
                controls: oxide_workbench::Controls {
                    custom: vec![oxide_workbench::ToolControl {
                        icon: oxide_ui::icons::refresh().clone(),
                        title: "Refresh".into(),
                        action: REFRESH,
                    }],
                    ..Default::default()
                },
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    window::content(tree, s2.clone())
                }),
            }],
            actions: vec![
                (SYNC_KEYS, "Sync Anchor Keys".into(), None),
                (REFRESH, "Refresh Solana Cluster".into(), None),
            ],
            settings: settings(),
            // The test validator's ledger and Anchor's own folder.
            excluded_dirs: vec![".anchor", "test-ledger"],
            completions: vec![anchor_toml::completion()],
            inspections: anchor_toml::inspections(),
            build_files: vec!["Anchor.toml"],
            tasks: vec![Box::new(SolanaTask::new(root.to_path_buf(), shared))],
            ..Default::default()
        }
    }
}

pub fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::list(NETWORKS, "Custom networks", PAGE, oxide_ui::kit::widgets::ListItems::Text)
            .help("Clusters besides Solana's, one per line as name = https://rpc.example.org: offered in the Solana window.")
            .per_project(),
        SettingDef::text(WALLET, "Wallet keypair", PAGE, "")
            .help("The keypair file whose address the Solana window shows. Empty: Anchor.toml's provider.wallet, else ~/.config/solana/id.json. Only its public half is read.")
            .per_project(),
    ]
}

/// What the project's files say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub cluster: String,
    pub wallet: Option<PathBuf>,
    /// (cluster, program, id) from `[programs.*]`.
    pub ids: Vec<(String, String, String)>,
}

/// `Anchor.toml` read.
pub fn read_project(root: &Path) -> Project {
    let text = std::fs::read_to_string(root.join("Anchor.toml")).unwrap_or_default();
    let mut p = Project {
        cluster: "localnet".into(),
        ..Default::default()
    };
    for e in anchor_toml::entries(&text) {
        if e.section == "provider" && e.key == "cluster" {
            p.cluster = e.value.clone();
        } else if e.section == "provider" && e.key == "wallet" {
            p.wallet = Some(anchor_toml::wallet_path(root, &e.value));
        } else if let Some(c) = e.section.strip_prefix("programs.") {
            p.ids.push((c.to_string(), e.key.clone(), e.value.clone()));
        }
    }
    p
}

/// What a worker sends back.
enum Done {
    Refreshed {
        cluster: String,
        balance: Option<Result<f64, String>>,
        deployed: Vec<(String, Result<bool, String>)>,
    },
    Note(String),
    Found(Result<(bool, String), String>),
}

pub struct SolanaTask {
    root: PathBuf,
    shared: Rc<Shared>,
    waker: Option<Waker>,
    networks: Vec<rpc::Cluster>,
    wallet_setting: String,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    /// The view's cluster when last looked at.
    shown_cluster: String,
    loaded: bool,
    runs: Vec<RunRequest>,
}

impl SolanaTask {
    pub fn new(root: PathBuf, shared: Rc<Shared>) -> Self {
        let (tx, rx) = channel();
        Self {
            root,
            shared,
            waker: None,
            networks: Vec::new(),
            wallet_setting: String::new(),
            tx,
            rx,
            shown_cluster: String::new(),
            loaded: false,
            runs: Vec::new(),
        }
    }

    fn clusters(&self, project: &Project) -> Vec<rpc::Cluster> {
        let mut all = rpc::known();
        all.extend(self.networks.iter().cloned());
        // Anchor.toml's own URL.
        if let Some(c) = rpc::cluster(&project.cluster, &all)
            && !all.iter().any(|a| a.name == c.name)
        {
            all.push(c);
        }
        all
    }

    /// The model from the files (no network).
    fn load(&mut self) -> Model {
        let project = read_project(&self.root);
        let clusters = self.clusters(&project);
        let mut m = self.shared.model.borrow().clone();
        m.clusters = clusters
            .iter()
            .map(|c| (c.name.clone(), c.url.clone()))
            .collect();
        if m.cluster.is_empty() || !m.clusters.iter().any(|(n, _)| *n == m.cluster) {
            m.cluster = rpc::cluster(&project.cluster, &clusters)
                .map_or_else(|| "localnet".into(), |c| c.name);
        }
        let wallet = if self.wallet_setting.trim().is_empty() {
            project
                .wallet
                .clone()
                .unwrap_or_else(|| anchor_toml::wallet_path(&self.root, "~/.config/solana/id.json"))
        } else {
            anchor_toml::wallet_path(&self.root, self.wallet_setting.trim())
        };
        m.wallet = std::fs::read_to_string(&wallet)
            .ok()
            .and_then(|j| keys::keypair_address(&j));
        m.wallet_note = if m.wallet.is_some() {
            format!("from {}", wallet.display())
        } else {
            format!("no keypair at {}", wallet.display())
        };
        m.programs = keys::programs(&self.root)
            .into_iter()
            .map(|(name, _)| {
                let id = std::fs::read_to_string(keys::keypair_path(&self.root, &name))
                    .ok()
                    .and_then(|j| keys::keypair_address(&j))
                    .or_else(|| {
                        project
                            .ids
                            .iter()
                            .find(|(c, n, _)| *n == name && (*c == m.cluster || c == "localnet"))
                            .map(|(_, _, id)| id.clone())
                    });
                let old = m
                    .programs
                    .iter()
                    .find(|p| p.name == name)
                    .and_then(|p| p.deployed.clone());
                Program {
                    name,
                    id,
                    deployed: old,
                }
            })
            .collect();
        m
    }

    fn url(&self, m: &Model) -> Option<String> {
        m.clusters
            .iter()
            .find(|(n, _)| *n == m.cluster)
            .map(|(_, u)| u.clone())
    }

    fn refresh(&mut self) {
        let mut m = self.load();
        let Some(url) = self.url(&m) else { return };
        m.busy = Some(format!("Asking {url}…"));
        m.balance = None;
        for p in &mut m.programs {
            p.deployed = None;
        }
        let wallet = m.wallet.clone();
        let ids: Vec<(String, String)> = m
            .programs
            .iter()
            .filter_map(|p| Some((p.name.clone(), p.id.clone()?)))
            .collect();
        let cluster = m.cluster.clone();
        self.shared.show(m);
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let balance = wallet.map(|w| rpc::balance(&url, &w));
            let deployed = ids
                .into_iter()
                .map(|(n, id)| (n, rpc::deployed(&url, &id)))
                .collect();
            let _ = tx.send(Done::Refreshed {
                cluster,
                balance,
                deployed,
            });
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    fn spawn(&self, f: impl FnOnce() -> Done + Send + 'static) {
        let tx = self.tx.clone();
        let waker = self.waker.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    fn note(&self, n: impl Into<String>) {
        let mut m = self.shared.model.borrow().clone();
        m.note = Some(n.into());
        self.shared.show(m);
    }

    fn act(&mut self, a: Ask) {
        let m = self.shared.model.borrow().clone();
        let url = self.url(&m);
        let cluster = m
            .clusters
            .iter()
            .find(|(n, _)| *n == m.cluster)
            .map(|(n, u)| rpc::Cluster {
                name: n.clone(),
                url: u.clone(),
            });
        match a {
            Ask::Refresh => self.refresh(),
            Ask::CopyAddress => {
                if let Some(w) = &m.wallet {
                    oxide_ui::clipboard::set(w);
                    self.note("Copied the wallet's address");
                }
            }
            Ask::CopyId(id) => {
                oxide_ui::clipboard::set(&id);
                self.note(format!("Copied {id}"));
            }
            Ask::Explorer(what, tx) => {
                if let Some(c) = cluster {
                    oxide_ui::open_url(&rpc::explorer_url(&c, &what, tx));
                }
            }
            Ask::Deploy(program) => {
                let values = Values::from([
                    ("command".to_string(), "deploy".to_string()),
                    ("cluster".to_string(), m.cluster.clone()),
                    ("args".to_string(), format!("--program-name {program}")),
                ]);
                self.runs.push(RunRequest {
                    kind: run::KIND.into(),
                    name: format!("Deploy {program}"),
                    values,
                });
            }
            Ask::SyncKeys => self.sync_keys(),
            Ask::Airdrop => {
                let (Some(url), Some(w)) = (url, m.wallet.clone()) else {
                    return;
                };
                let mut m2 = m.clone();
                m2.busy = Some("Asking for 1 SOL…".into());
                self.shared.show(m2);
                self.spawn(move || {
                    Done::Note(match rpc::airdrop(&url, &w, 1.0) {
                        Ok(sig) => format!("Airdrop asked: {sig}"),
                        Err(e) => format!("The airdrop failed: {e}"),
                    })
                });
            }
            Ask::LookUp => {
                let q = self.shared.query.get().map(|s| s.get()).unwrap_or_default();
                let Some(url) = url else { return };
                if q.trim().is_empty() {
                    return;
                }
                self.spawn(move || {
                    Done::Found(
                        rpc::look_up(&url, &q).map(|(tx, v)| {
                            (tx, serde_json::to_string_pretty(&v).unwrap_or_default())
                        }),
                    )
                });
            }
            Ask::OpenLookUp => {
                let q = self.shared.query.get().map(|s| s.get()).unwrap_or_default();
                let q = q.trim().to_string();
                if let (Some(c), Some(b)) = (cluster, keys::unbase58(&q)) {
                    oxide_ui::open_url(&rpc::explorer_url(&c, &q, b.len() == 64));
                }
            }
        }
    }

    fn sync_keys(&mut self) {
        match keys::sync(&self.root) {
            Ok(changes) if changes.is_empty() => {
                self.note("The program IDs already match their keypairs")
            }
            Ok(changes) => {
                let n = changes.len();
                let mut failed = None;
                for (p, t) in changes {
                    if let Err(e) = std::fs::write(&p, t) {
                        failed = Some(format!("{}: {e}", p.display()));
                    }
                }
                let m = self.load();
                self.shared.show(m);
                self.note(
                    failed.unwrap_or_else(|| format!("Synced the program IDs ({n} files changed)")),
                );
            }
            Err(e) => self.note(e),
        }
    }
}

impl BackgroundTask for SolanaTask {
    fn start(&mut self, waker: Waker) {
        self.waker = Some(waker);
        let m = self.load();
        self.shown_cluster = m.cluster.clone();
        self.shared.show(m);
    }

    fn poll(&mut self, _tree: &mut WidgetTree) -> Option<String> {
        // The first time the window's shown: ask the cluster.
        if !self.loaded && self.shared.state.get().is_some() {
            self.loaded = true;
            self.refresh();
        }
        // A cluster picked.
        if let Some(c) = self.shared.cluster.get() {
            let picked = c.get();
            if picked != self.shown_cluster && !picked.is_empty() {
                self.shown_cluster = picked.clone();
                let mut m = self.shared.model.borrow().clone();
                m.cluster = picked;
                *self.shared.model.borrow_mut() = m;
                self.refresh();
            }
        }
        let asks: Vec<Ask> = std::mem::take(&mut *self.shared.asks.borrow_mut());
        for a in asks {
            self.act(a);
        }
        while let Ok(d) = self.rx.try_recv() {
            let mut m = self.shared.model.borrow().clone();
            match d {
                Done::Refreshed {
                    cluster,
                    balance,
                    deployed,
                } => {
                    if cluster != m.cluster {
                        continue;
                    }
                    m.busy = None;
                    m.balance = balance;
                    for (n, d) in deployed {
                        if let Some(p) = m.programs.iter_mut().find(|p| p.name == n) {
                            p.deployed = Some(d);
                        }
                    }
                }
                Done::Note(n) => {
                    m.busy = None;
                    m.note = Some(n);
                }
                Done::Found(f) => m.found = Some(f),
            }
            self.shared.show(m);
        }
        None
    }

    fn perform(&mut self, action: &Action, _waker: &Waker) -> bool {
        if *action == SYNC_KEYS {
            self.sync_keys();
            true
        } else if *action == REFRESH {
            self.refresh();
            true
        } else {
            false
        }
    }

    fn settings_changed(&mut self, s: &Settings) {
        self.networks = rpc::custom(&s.list(NETWORKS).join("\n"));
        self.wallet_setting = s.text(WALLET);
        if self.waker.is_some() {
            let m = self.load();
            self.shared.show(m);
        }
    }

    fn files_changed(&mut self, paths: &[PathBuf], _waker: &Waker) {
        if paths.iter().any(|p| {
            p.file_name().is_some_and(|n| n == "Anchor.toml")
                || p.to_string_lossy().contains("target/deploy")
        }) {
            let m = self.load();
            self.shared.show(m);
        }
    }

    fn take_runs(&mut self) -> Vec<RunRequest> {
        std::mem::take(&mut self.runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_project() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-anchor-project-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("keys")).unwrap();
        std::fs::write(
            dir.join("Anchor.toml"),
            "[programs.devnet]\ncounter = \"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS\"\n\n[provider]\ncluster = \"Devnet\"\nwallet = \"keys/id.json\"\n",
        )
        .unwrap();
        let p = read_project(&dir);
        assert_eq!(p.cluster, "Devnet");
        assert_eq!(p.wallet, Some(dir.join("keys/id.json")));
        assert_eq!(p.ids[0].1, "counter");
        assert!(AnchorProfile.detect(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The task's model from the files, the wallet's public half read.
    #[test]
    fn the_window_model() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-anchor-model-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(dir.join("programs/counter/src")).unwrap();
        std::fs::write(
            dir.join("programs/counter/Cargo.toml"),
            "[package]\nname = \"counter\"\n",
        )
        .unwrap();
        let mut kp = vec![5u8; 32];
        kp.extend([0u8; 31]);
        kp.push(1);
        std::fs::write(dir.join("id.json"), serde_json::to_string(&kp).unwrap()).unwrap();
        std::fs::write(
            dir.join("Anchor.toml"),
            "[programs.localnet]\ncounter = \"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS\"\n\n[provider]\ncluster = \"localnet\"\nwallet = \"id.json\"\n",
        )
        .unwrap();
        let mut t = SolanaTask::new(dir.clone(), Rc::new(Shared::default()));
        t.networks = rpc::custom("staging = https://rpc.example.org");
        let m = t.load();
        assert_eq!(m.cluster, "localnet");
        assert_eq!(
            m.wallet.as_deref(),
            Some("11111111111111111111111111111112")
        );
        assert!(m.clusters.iter().any(|(n, _)| n == "staging"));
        assert_eq!(
            m.programs[0].id.as_deref(),
            Some("Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS")
        );
        // Deploy asks for a run of the Anchor configuration.
        t.shared.show(m);
        t.act(Ask::Deploy("counter".into()));
        let runs = t.take_runs();
        assert_eq!(runs[0].kind, run::KIND);
        assert_eq!(runs[0].values["args"], "--program-name counter");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
