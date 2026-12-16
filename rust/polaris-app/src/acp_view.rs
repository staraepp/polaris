//! Settings → ACP Agents: agents that speak the Agent Client Protocol, from the public registry
//! (`polaris-core/src/acp_registry.rs`) or added by hand. Each becomes a model in the picker.

use crate::app::*;
use crate::settings_view::{card, setting_row, small_button};
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::{Column, column, container, row, text_input};
use iced::{Alignment, Length, Task};
use polaris_core::acp_registry::{self, Launch, RegistryAgent};

#[derive(Debug, Clone, Copy)]
pub enum Field {
    Query,
    Name,
    Command,
    Args,
}

#[derive(Debug, Clone)]
pub enum AcpMsg {
    Type(Field, String),
    Browse,
    Loaded(Result<Vec<RegistryAgent>, String>),
    Add(String),
    AddCustom,
    Remove(String),
}

#[derive(Default)]
pub struct AcpUi {
    query: String,
    name: String,
    command: String,
    args: String,
    registry: Option<Result<Vec<RegistryAgent>, String>>,
    loading: bool,
    note: Option<(String, bool)>,
}

impl App {
    /// Tells the model picker which ACP agents exist.
    pub fn sync_acp_models(&self) {
        let list: Vec<(String, String)> = self.store.state.acp_agents.iter().map(|a| (a.id.clone(), a.name.clone())).collect();
        polaris_core::catalog::set_acp_agents(&list);
    }

    pub fn acp_update(&mut self, msg: AcpMsg) -> Task<Msg> {
        self.acp.note = None;
        match msg {
            AcpMsg::Type(f, v) => match f {
                Field::Query => self.acp.query = v,
                Field::Name => self.acp.name = v,
                Field::Command => self.acp.command = v,
                Field::Args => self.acp.args = v,
            },
            AcpMsg::Browse => {
                if self.acp.loading {
                    return Task::none();
                }
                self.acp.loading = true;
                return Task::perform(async { acp_registry::fetch().await.map_err(|e| format!("{e:#}")) }, |r| Msg::Acp(AcpMsg::Loaded(r)));
            }
            AcpMsg::Loaded(r) => {
                self.acp.loading = false;
                self.acp.registry = Some(r);
            }
            AcpMsg::Add(id) => {
                let agent = self.acp.registry.iter().flatten().flatten().find(|a| a.id == id).and_then(RegistryAgent::to_agent);
                match agent {
                    Some(a) => self.add_acp_agent(a),
                    None => self.acp.note = Some(("That entry only ships as a downloaded program, which Polaris does not install.".into(), true)),
                }
            }
            AcpMsg::AddCustom => match acp_registry::custom(&self.acp.name, &self.acp.command, &self.acp.args) {
                Ok(a) => {
                    self.add_acp_agent(a);
                    (self.acp.name, self.acp.command, self.acp.args) = Default::default();
                }
                Err(e) => self.acp.note = Some((format!("{e}"), true)),
            },
            AcpMsg::Remove(id) => {
                self.store.state.acp_agents.retain(|a| a.id != id);
                self.sync_acp_models();
                self.persist();
            }
        }
        Task::none()
    }

    fn add_acp_agent(&mut self, agent: polaris_core::model::AcpAgent) {
        if self.store.state.acp_agents.iter().any(|a| a.id == agent.id) {
            self.acp.note = Some((format!("{} is already added.", agent.name), true));
            return;
        }
        self.acp.note = Some((format!("Added {}. Pick it in the model list (the plug icon).", agent.name), false));
        self.store.state.acp_agents.push(agent);
        self.sync_acp_models();
        self.persist();
    }

    pub fn s_acp(&self, t: Tokens) -> Column<'_, Msg> {
        let field = |hint: &'static str, value: &str, width: Length, f: Field, submit: Msg| -> El<'_> {
            text_input(hint, value)
                .font(crate::uifont::current())
                .on_input(move |v| Msg::Acp(AcpMsg::Type(f, v)))
                .on_submit(submit)
                .size(t.s(13.0))
                .padding([7, 10])
                .width(width)
                .style(move |_, s| input_style(t, s))
                .into()
        };
        let note = |s: &str, bad: bool| -> El<'_> { text(s.to_owned()).size(t.s(12.0)).color(if bad { t.error } else { t.muted_foreground }).into() };

        // Added agents.
        let mut added: Vec<El<'_>> = vec![];
        for a in &self.store.state.acp_agents {
            let found = polaris_core::provider::locate_name(&a.command).is_some();
            let line = format!("{} {}", a.command, a.args.join(" "));
            let state = if found { line } else { format!("{} not found on this computer. {line}", a.command) };
            added.push(setting_row(t, &a.name, &state, small_button(t, "Remove", Msg::Acp(AcpMsg::Remove(a.id.clone())), true)));
        }
        if added.is_empty() {
            added.push(container(note("No ACP agents yet. Browse the registry or add one by hand.", false)).padding([14, 16]).into());
        }
        let mut page = column![
            text("Any agent that speaks the Agent Client Protocol can run here, next to Claude Code, Codex, Antigravity and OpenCode. Each one shows up as a model (the plug icon) you pick per thread. Access levels decide what it may do: it cannot ask you question by question.")
                .size(t.s(12.0))
                .color(t.muted_foreground),
            card(t, Some("Your ACP agents"), added),
        ]
        .spacing(16);

        // Registry.
        let browse = small_button(t, if self.acp.loading { "Reading…" } else { "Browse the registry" }, Msg::Acp(AcpMsg::Browse), false);
        let mut reg: Vec<El<'_>> = vec![container(
            column![
                row![
                    text("The public list at cdn.agentclientprotocol.com. Opening it downloads one small file and sends nothing about you. Agents run through npx or uvx, so those must be installed.")
                        .size(t.s(12.0))
                        .color(t.muted_foreground)
                        .width(Length::Fill),
                    browse
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            ]
            .spacing(10),
        )
        .padding(16)
        .into()];
        match &self.acp.registry {
            Some(Ok(list)) => {
                reg.push(container(field("Search agents", &self.acp.query, Length::Fill, Field::Query, Msg::Acp(AcpMsg::Type(Field::Query, self.acp.query.clone())))).padding([0, 16]).into());
                for a in acp_registry::search(list, &self.acp.query).into_iter().take(40) {
                    let added = self.store.state.acp_agents.iter().any(|x| x.id == a.id);
                    let runner_missing = a.runner().is_some_and(|r| polaris_core::provider::locate_name(r).is_none());
                    let desc = match (&a.launch, runner_missing) {
                        (Launch::BinaryOnly, _) => format!("{} Needs a downloaded program: not supported here.", a.description),
                        (_, true) => format!("{} Needs {} on this computer.", a.description, a.runner().unwrap_or("npx")),
                        _ => a.description.clone(),
                    };
                    let control: El<'_> = if added {
                        text("Added").size(t.s(12.0)).color(t.muted_foreground).into()
                    } else if matches!(a.launch, Launch::BinaryOnly) {
                        text("Unavailable").size(t.s(12.0)).color(t.muted_foreground).into()
                    } else {
                        small_button(t, "Add", Msg::Acp(AcpMsg::Add(a.id.clone())), false)
                    };
                    reg.push(setting_row(t, &format!("{} {}", a.name, a.version), &ellipsize(&desc, 150), control));
                }
            }
            Some(Err(e)) => reg.push(container(note(e, true)).padding([0, 16]).into()),
            None => {}
        }
        page = page.push(card(t, Some("Registry"), reg));

        // By hand.
        let add = Msg::Acp(AcpMsg::AddCustom);
        let form = column![
            row![
                field("Name", &self.acp.name, Length::FillPortion(2), Field::Name, add.clone()),
                field("Program, such as my-agent", &self.acp.command, Length::FillPortion(3), Field::Command, add.clone()),
            ]
            .spacing(8),
            row![field("Arguments, such as --acp", &self.acp.args, Length::Fill, Field::Args, add.clone()), small_button(t, "Add agent", add, false)].spacing(8).align_y(Alignment::Center),
        ]
        .spacing(8);
        page = page.push(card(t, Some("Add by hand"), vec![container(form).padding(16).into()]));
        if let Some((n, bad)) = &self.acp.note {
            page = page.push(note(n, *bad));
        }
        page
    }
}
