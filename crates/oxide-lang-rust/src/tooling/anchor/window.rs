//! The Solana tool window (S26, RustRover's): the cluster (Solana's, the
//! project's `Anchor.toml` one, or a custom network from the settings),
//! the wallet's address and balance (an airdrop off mainnet), the
//! workspace's programs with their IDs, whether each is deployed there,
//! Copy Program ID, Deploy and the explorer's page, Sync Anchor Keys, and
//! an explorer: an address's account or a transaction looked up on the
//! cluster. A declarative view (ADR 0003) over a model the profile's task
//! fills from worker threads.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::kit::view::{
    Component, State, View, ViewCx, ViewExt, button, divider, label, picker, text_field,
};
use oxide_ui::kit::widgets::Panel;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{hstack, vstack};

/// A program as the window shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub name: String,
    /// Its keypair's address, else Anchor.toml's for the cluster.
    pub id: Option<String>,
    /// Deployed on the cluster: unknown until asked.
    pub deployed: Option<Result<bool, String>>,
}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    /// (name, RPC address).
    pub clusters: Vec<(String, String)>,
    pub cluster: String,
    pub wallet: Option<String>,
    /// Where the wallet comes from, or why there's none.
    pub wallet_note: String,
    pub balance: Option<Result<f64, String>>,
    pub programs: Vec<Program>,
    /// What's being done (a refresh, an airdrop).
    pub busy: Option<String>,
    /// The last thing said (done, failed).
    pub note: Option<String>,
    /// The explorer's answer: a transaction or not, and its JSON.
    pub found: Option<Result<(bool, String), String>>,
}

/// What the window asks of the task.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Refresh,
    Airdrop,
    CopyAddress,
    CopyId(String),
    Deploy(String),
    Explorer(String, bool),
    SyncKeys,
    LookUp,
    OpenLookUp,
}

/// Shared by the view and the task (the UI thread's).
#[derive(Default)]
pub struct Shared {
    pub model: RefCell<Model>,
    /// The view's state handles, once it's built.
    pub state: Cell<Option<State<Model>>>,
    pub cluster: Cell<Option<State<String>>>,
    pub query: Cell<Option<State<String>>>,
    pub asks: RefCell<Vec<Ask>>,
}

impl Shared {
    /// Show a new model.
    pub fn show(&self, m: Model) {
        *self.model.borrow_mut() = m.clone();
        if let Some(s) = self.state.get() {
            s.set(m);
        }
    }
}

#[derive(Clone)]
pub struct SolanaView {
    pub shared: Rc<Shared>,
}

impl PartialEq for SolanaView {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.shared, &o.shared)
    }
}

fn short(id: &str) -> String {
    if id.len() > 16 {
        format!("{}…{}", &id[..6], &id[id.len() - 6..])
    } else {
        id.to_string()
    }
}

impl Component for SolanaView {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let sh = self.shared.clone();
        let model = cx.state(|| sh.model.borrow().clone());
        let first = sh.model.borrow().cluster.clone();
        let cluster = cx.state(move || first);
        let query = cx.state(String::new);
        sh.state.set(Some(model));
        sh.cluster.set(Some(cluster));
        sh.query.set(Some(query));
        let m = model.get();
        let ask = |a: Ask| {
            let sh = sh.clone();
            move || sh.asks.borrow_mut().push(a.clone())
        };
        let options: Vec<(String, String)> = m
            .clusters
            .iter()
            .map(|(n, _)| (n.clone(), n.clone()))
            .collect();
        let airdrop = m
            .clusters
            .iter()
            .find(|(n, _)| *n == m.cluster)
            .is_some_and(|(_, u)| !u.contains("mainnet"));
        let balance = match &m.balance {
            None => "Balance: …".to_string(),
            Some(Ok(b)) => format!("Balance: {b} SOL"),
            Some(Err(e)) => format!("Balance unknown: {e}"),
        };
        let rows: Vec<_> = m
            .programs
            .iter()
            .map(|p| {
                let status = match &p.deployed {
                    None => "",
                    Some(Ok(true)) => "deployed",
                    Some(Ok(false)) => "not deployed",
                    Some(Err(_)) => "unknown",
                };
                let id = p.id.clone().unwrap_or_default();
                let shown = if id.is_empty() {
                    "not built".to_string()
                } else {
                    short(&id)
                };
                vstack![
                    hstack![
                        label(p.name.clone()).bold(),
                        label(shown).mono(),
                        label(status).secondary(),
                    ]
                    .spacing(8.0),
                    hstack![
                        (!id.is_empty()).then(|| button("Copy ID")
                            .compact()
                            .on_click(ask(Ask::CopyId(id.clone())))),
                        button("Deploy")
                            .compact()
                            .on_click(ask(Ask::Deploy(p.name.clone()))),
                        (!id.is_empty()).then(|| button("Explorer")
                            .compact()
                            .on_click(ask(Ask::Explorer(id.clone(), false)))),
                    ]
                    .spacing(6.0),
                ]
                .spacing(4.0)
            })
            .collect();
        let found = match &m.found {
            None => None,
            Some(Ok((tx, json))) => Some(
                label(format!(
                    "{}\n{}",
                    if *tx { "Transaction" } else { "Account" },
                    json.lines().take(30).collect::<Vec<_>>().join("\n")
                ))
                .mono()
                .size(11.0),
            ),
            Some(Err(e)) => Some(label(e.clone()).color(oxide_ui::theme::EDITOR_ERROR)),
        };
        vstack![
            hstack![
                label("Cluster").secondary(),
                picker(options, cluster).width(170.0),
                button("Refresh").compact().on_click(ask(Ask::Refresh)),
            ]
            .spacing(8.0),
            label(match &m.wallet {
                Some(w) => format!("Wallet {}", short(w)),
                None => "No wallet".to_string(),
            })
            .bold(),
            label(m.wallet_note.clone()).secondary().size(11.0),
            label(balance),
            hstack![
                m.wallet.is_some().then(|| button("Copy Address")
                    .compact()
                    .on_click(ask(Ask::CopyAddress))),
                (m.wallet.is_some() && airdrop).then(|| button("Airdrop 1 SOL")
                    .compact()
                    .on_click(ask(Ask::Airdrop))),
            ]
            .spacing(8.0),
            divider(),
            hstack![
                label("Programs").bold(),
                button("Sync Anchor Keys")
                    .compact()
                    .on_click(ask(Ask::SyncKeys)),
            ]
            .spacing(8.0),
            m.programs
                .is_empty()
                .then(|| label("No programs in programs/").secondary()),
            oxide_ui::kit::view::vstack(rows).spacing(10.0),
            divider(),
            label("Explorer").bold(),
            text_field("An address or a transaction's signature", query),
            hstack![
                button("Look Up").compact().on_click(ask(Ask::LookUp)),
                button("Open in Solana Explorer")
                    .compact()
                    .on_click(ask(Ask::OpenLookUp)),
            ]
            .spacing(6.0),
            found,
            m.busy.clone().map(|b| label(b).secondary()),
            m.note.clone().map(|n| label(n).secondary()),
        ]
        .spacing(8.0)
        .padding(10.0)
    }
}

/// The window's content.
pub fn content(tree: &mut WidgetTree, shared: Rc<Shared>) -> WidgetId {
    let host = tree.add(Panel::new(oxide_ui::kit::taffy::Style {
        flex_direction: oxide_ui::kit::taffy::FlexDirection::Column,
        flex_grow: 1.0,
        ..Default::default()
    }));
    oxide_ui::kit::view::hosting(tree, host, SolanaView { shared });
    host
}
