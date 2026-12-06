//! Settings → Connections: SSH hosts, and projects that live on them.

use crate::app::*;
use crate::settings_view::{card, setting_row, small_button};
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::{Column, column, container, row, text_input};
use iced::{Alignment, Length, Task};
use polaris_core::model::{Project, SshHost, new_id};
use polaris_core::remote::{Remote, check_dir, check_target, probe};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy)]
pub enum Field {
    Name,
    Target,
    Port,
}

#[derive(Debug, Clone)]
pub enum ConnMsg {
    Type(Field, String),
    Add,
    Remove(String),
    Test(String),
    Tested(String, Result<Vec<String>, String>),
    TypeDir(String, String),
    AddProject(String),
    Checked(String, String, Result<Vec<String>, String>),
}

#[derive(Default)]
pub struct Connections {
    name: String,
    target: String,
    port: String,
    /// Folder field per host.
    dirs: HashMap<String, String>,
    /// Last thing each host said.
    status: HashMap<String, String>,
    error: Option<String>,
}

fn found(agents: &[String]) -> String {
    if agents.is_empty() { "Connected. No agent CLI found there: install claude, codex or opencode on that machine.".into() } else { format!("Connected. Found {}.", agents.join(", ")) }
}

impl App {
    fn host(&self, id: &str) -> Option<&SshHost> {
        self.store.state.hosts.iter().find(|h| h.id == id)
    }

    /// For a remote project, how to reach it and the folder there.
    pub fn remote_of(&self, project: &Project) -> Result<Option<(Remote, String)>, String> {
        match &project.remote {
            None => Ok(None),
            Some(at) => match self.host(&at.host_id) {
                Some(h) => Ok(Some((h.remote(), at.dir.clone()))),
                None => Err("The SSH host of this project was removed. Add it again under Settings, Connections.".into()),
            },
        }
    }

    /// Where a project is, as shown to people.
    pub fn location(&self, project: &Project) -> String {
        match &project.remote {
            None => project.path.to_string_lossy().into_owned(),
            Some(at) => format!("{}:{}", self.host(&at.host_id).map_or("removed host", |h| &h.target), at.dir),
        }
    }

    pub fn conn_update(&mut self, msg: ConnMsg) -> Task<Msg> {
        self.conn.error = None;
        match msg {
            ConnMsg::Type(f, v) => match f {
                Field::Name => self.conn.name = v,
                Field::Target => self.conn.target = v,
                Field::Port => self.conn.port = v.chars().filter(char::is_ascii_digit).take(5).collect(),
            },
            ConnMsg::Add => {
                let target = self.conn.target.trim().to_owned();
                let port = match self.conn.port.as_str() {
                    "" => Ok(None),
                    p => p.parse::<u16>().ok().filter(|p| *p > 0).map(Some).ok_or("The port must be between 1 and 65535."),
                };
                match (check_target(&target), port) {
                    (Err(e), _) => self.conn.error = Some(format!("{e}")),
                    (_, Err(e)) => self.conn.error = Some(e.into()),
                    (Ok(()), Ok(port)) => {
                        let name = Some(self.conn.name.trim()).filter(|n| !n.is_empty()).unwrap_or(&target).to_owned();
                        let id = new_id("host");
                        self.store.state.hosts.push(SshHost { id: id.clone(), name, target, port });
                        (self.conn.name, self.conn.target, self.conn.port) = Default::default();
                        self.persist();
                        return self.conn_update(ConnMsg::Test(id));
                    }
                }
            }
            ConnMsg::Remove(id) => {
                let used = self.store.state.projects.iter().any(|p| !p.hidden && p.remote.as_ref().is_some_and(|r| r.host_id == id));
                if used {
                    self.conn.error = Some("Remove the projects on this host first (right-click them in the sidebar).".into());
                } else {
                    self.store.state.hosts.retain(|h| h.id != id);
                    self.persist();
                }
            }
            ConnMsg::Test(id) => {
                let Some(remote) = self.host(&id).map(SshHost::remote) else { return Task::none() };
                self.conn.status.insert(id.clone(), "Connecting…".into());
                return Task::perform(async move { probe(&remote, None).await.map_err(|e| format!("{e:#}")) }, move |r| Msg::Conn(ConnMsg::Tested(id.clone(), r)));
            }
            ConnMsg::Tested(id, r) => {
                self.conn.status.insert(id, r.map_or_else(|e| e, |a| found(&a)));
            }
            ConnMsg::TypeDir(id, v) => drop(self.conn.dirs.insert(id, v)),
            ConnMsg::AddProject(id) => {
                let Some(remote) = self.host(&id).map(SshHost::remote) else { return Task::none() };
                let dir = self.conn.dirs.get(&id).map(|d| d.trim().to_owned()).unwrap_or_default();
                if let Err(e) = check_dir(&dir) {
                    self.conn.status.insert(id, e.to_string());
                    return Task::none();
                }
                self.conn.status.insert(id.clone(), "Checking the folder…".into());
                let asked = dir.clone();
                return Task::perform(async move { probe(&remote, Some(&asked)).await.map_err(|e| format!("{e:#}")) }, move |r| Msg::Conn(ConnMsg::Checked(id.clone(), dir.clone(), r)));
            }
            ConnMsg::Checked(id, dir, r) => match r {
                Err(e) => drop(self.conn.status.insert(id, e)),
                Ok(agents) => match self.store.add_remote_project(&id, &dir) {
                    Ok(_) => {
                        self.conn.dirs.remove(&id);
                        self.conn.status.insert(id, format!("Project added to the sidebar. {}", found(&agents)));
                    }
                    Err(e) => drop(self.conn.status.insert(id, format!("{e:#}"))),
                },
            },
        }
        Task::none()
    }

    pub fn s_connections(&self, t: Tokens) -> Column<'_, Msg> {
        let field = |hint: &'static str, value: &str, width: Length, on: Box<dyn Fn(String) -> Msg>, submit: Msg| -> El<'_> {
            text_input(hint, value)
                .font(crate::uifont::current())
                .on_input(on)
                .on_submit(submit)
                .size(t.s(13.0))
                .padding([7, 10])
                .width(width)
                .style(move |_, s| input_style(t, s))
                .into()
        };
        let typed = |f: Field| -> Box<dyn Fn(String) -> Msg> { Box::new(move |v| Msg::Conn(ConnMsg::Type(f, v))) };
        let add = Msg::Conn(ConnMsg::Add);
        let form = row![
            field("Name (optional)", &self.conn.name, Length::FillPortion(2), typed(Field::Name), add.clone()),
            field("user@host", &self.conn.target, Length::FillPortion(3), typed(Field::Target), add.clone()),
            field("Port", &self.conn.port, Length::Fixed(76.0), typed(Field::Port), add.clone()),
            small_button(t, "Add host", add, false),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        let mut intro = column![
            text("Run agents on another machine over SSH. Polaris uses your system ssh with your keys and never asks for a password. The agent CLI must be installed and signed in on that machine.")
                .size(t.s(12.0))
                .color(t.muted_foreground),
            form
        ]
        .spacing(12);
        if let Some(e) = &self.conn.error {
            intro = intro.push(text(e.clone()).size(t.s(12.0)).color(t.error));
        }
        let mut page = column![card(t, Some("SSH hosts"), vec![container(intro).padding(16).into()])];
        for h in &self.store.state.hosts {
            let address = match h.port {
                Some(p) => format!("{}, port {p}", h.target),
                None => h.target.clone(),
            };
            let buttons = row![small_button(t, "Test", Msg::Conn(ConnMsg::Test(h.id.clone())), false), small_button(t, "Remove", Msg::Conn(ConnMsg::Remove(h.id.clone())), true)].spacing(8);
            let mut rows = vec![setting_row(t, &h.name, &address, buttons.into())];
            for p in self.store.state.projects.iter().filter(|p| !p.hidden && p.remote.as_ref().is_some_and(|r| r.host_id == h.id)) {
                rows.push(setting_row(t, &p.name, &self.location(p), iced::widget::space().into()));
            }
            let id = h.id.clone();
            let dir = self.conn.dirs.get(&h.id).map(String::as_str).unwrap_or_default();
            let go = Msg::Conn(ConnMsg::AddProject(h.id.clone()));
            let line = row![
                field("Folder on that machine, such as ~/app", dir, Length::Fill, Box::new(move |v| Msg::Conn(ConnMsg::TypeDir(id.clone(), v))), go.clone()),
                small_button(t, "Add project", go, false),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            let mut foot = column![line].spacing(10);
            if let Some(s) = self.conn.status.get(&h.id) {
                foot = foot.push(text(s.clone()).size(t.s(12.0)).color(t.muted_foreground));
            }
            rows.push(container(foot).padding([14, 16]).into());
            page = page.push(card(t, None, rows));
        }
        let limits = "Remote projects have no git panel, file changes, attachments or isolation. Pairing other devices, network access and T3 Connect need the Electron app's server and are not part of this app.";
        page.push(card(t, Some("Limits"), vec![container(text(limits).size(t.s(12.0)).color(t.muted_foreground)).padding([14, 16]).into()]))
    }
}
