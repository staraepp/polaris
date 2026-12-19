//! Settings → Scheduled Tasks, and the clock that runs them.

use crate::app::*;
use crate::theme::Tokens;
use crate::uifont::text;
use crate::view::*;
use iced::widget::{Column, button, column, container, row, space, text_editor};
use iced::{Alignment, Length, Task as Cmd};
use polaris_core::catalog::Access;
use polaris_core::model::*;
use polaris_core::schedule::{Due, RunStatus, Schedule, Task, WEEKDAYS, parse_time};
use polaris_core::settle::{local_offset, when_label};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Minutes,
    Hours,
    Days,
}

impl Unit {
    fn secs(self) -> u64 {
        match self {
            Unit::Minutes => 60,
            Unit::Hours => 3600,
            Unit::Days => 86_400,
        }
    }
}

impl std::fmt::Display for Unit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Unit::Minutes => "minutes",
            Unit::Hours => "hours",
            Unit::Days => "days",
        })
    }
}

/// A project in a pick list.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice(pub String, pub String);

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

/// The task being written or edited.
pub struct Draft {
    /// `None` for a new task.
    pub id: Option<String>,
    pub title: String,
    pub prompt: text_editor::Content,
    pub project_id: String,
    pub provider: ProviderKind,
    pub model: Option<String>,
    pub access: Access,
    pub same_thread: bool,
    pub fixed: bool,
    pub every: String,
    pub unit: Unit,
    pub time: String,
    pub weekdays: Vec<u8>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Edit {
    Title(String),
    Prompt(text_editor::Action),
    Project(String),
    Provider(ProviderKind),
    Access(Access),
    SameThread(bool),
    Fixed(bool),
    Every(String),
    Unit(Unit),
    Time(String),
    Weekday(u8),
}

#[derive(Debug, Clone)]
pub enum TaskMsg {
    New,
    Open(String),
    Edit(Edit),
    Save,
    Cancel,
    Enable(String, bool),
    RunNow(String),
    Delete(String),
}

impl Draft {
    fn schedule(&self) -> Result<Schedule, String> {
        if self.fixed {
            let minutes = parse_time(&self.time).ok_or("Write the time as HH:MM, such as 09:30.")?;
            let mut weekdays = self.weekdays.clone();
            weekdays.sort_unstable();
            Ok(Schedule::FixedTime { minutes, weekdays })
        } else {
            let n: u64 = self.every.trim().parse().ok().filter(|n| (1..=100_000).contains(n)).ok_or("The interval is a whole number, 1 or more.")?;
            Ok(Schedule::Interval { every_secs: n * self.unit.secs() })
        }
    }
}

impl App {
    fn draft_for(&self, task: Option<&Task>) -> Option<Draft> {
        let first = self.store.state.projects.iter().find(|p| !p.hidden)?.id.clone();
        let mut d = Draft {
            id: None,
            title: String::new(),
            prompt: text_editor::Content::new(),
            project_id: first,
            provider: self.settings().default_provider,
            model: None,
            access: Access::Auto,
            same_thread: false,
            fixed: true,
            every: "1".into(),
            unit: Unit::Hours,
            time: "09:00".into(),
            weekdays: vec![],
            error: None,
        };
        if let Some(t) = task {
            d.id = Some(t.id.clone());
            d.title = t.title.clone();
            d.prompt = text_editor::Content::with_text(&t.prompt);
            (d.project_id, d.provider, d.model, d.access, d.same_thread) = (t.project_id.clone(), t.provider, t.model.clone(), t.access, t.same_thread);
            match &t.schedule {
                Schedule::FixedTime { minutes, weekdays } => {
                    d.time = format!("{:02}:{:02}", minutes / 60, minutes % 60);
                    d.weekdays = weekdays.clone();
                }
                Schedule::Interval { every_secs } => {
                    d.fixed = false;
                    d.unit = [Unit::Days, Unit::Hours, Unit::Minutes].into_iter().find(|u| every_secs % u.secs() == 0).unwrap_or(Unit::Minutes);
                    d.every = (every_secs / d.unit.secs()).max(1).to_string();
                }
            }
        }
        Some(d)
    }

    pub fn task_update(&mut self, msg: TaskMsg) -> Cmd<Msg> {
        match msg {
            TaskMsg::New => {
                self.draft = self.draft_for(None);
                if self.draft.is_none() {
                    self.notice = Some("Add a project first: a task runs in one.".into());
                }
            }
            TaskMsg::Open(id) => {
                let task = self.store.state.tasks.iter().find(|t| t.id == id).cloned();
                self.draft = task.and_then(|t| self.draft_for(Some(&t)));
            }
            TaskMsg::Edit(edit) => {
                let Some(d) = &mut self.draft else { return Cmd::none() };
                d.error = None;
                match edit {
                    Edit::Title(v) => d.title = v,
                    Edit::Prompt(a) => d.prompt.perform(a),
                    Edit::Project(id) => d.project_id = id,
                    Edit::Provider(p) => {
                        if d.provider != p {
                            (d.provider, d.model) = (p, None);
                        }
                    }
                    Edit::Access(a) => d.access = a,
                    Edit::SameThread(v) => d.same_thread = v,
                    Edit::Fixed(v) => d.fixed = v,
                    Edit::Every(v) => d.every = v,
                    Edit::Unit(u) => d.unit = u,
                    Edit::Time(v) => d.time = v,
                    Edit::Weekday(day) => {
                        if let Some(i) = d.weekdays.iter().position(|x| *x == day) {
                            d.weekdays.remove(i);
                        } else {
                            d.weekdays.push(day);
                        }
                    }
                }
            }
            TaskMsg::Save => self.save_draft(),
            TaskMsg::Cancel => self.draft = None,
            TaskMsg::Enable(id, on) => {
                let offset = local_offset();
                if let Some(t) = self.store.state.tasks.iter_mut().find(|t| t.id == id) {
                    t.enabled = on;
                    t.reschedule(now_secs(), offset);
                }
                self.persist();
            }
            TaskMsg::RunNow(id) => return self.run_task(&id),
            TaskMsg::Delete(id) => {
                self.store.state.tasks.retain(|t| t.id != id);
                self.persist();
            }
        }
        Cmd::none()
    }

    fn save_draft(&mut self) {
        let Some(d) = &mut self.draft else { return };
        let prompt = d.prompt.text().trim().to_owned();
        let schedule = match d.schedule() {
            _ if d.title.trim().is_empty() => Err("Give the task a name.".to_owned()),
            _ if prompt.is_empty() => Err("Write what the agent should do.".to_owned()),
            s => s,
        };
        let schedule = match schedule {
            Ok(s) => s,
            Err(e) => {
                d.error = Some(e);
                return;
            }
        };
        let id = d.id.clone().unwrap_or_else(|| new_id("task"));
        let old = self.store.state.tasks.iter().find(|t| t.id == id).cloned();
        let mut task = Task {
            id: id.clone(),
            title: d.title.trim().to_owned(),
            prompt,
            enabled: old.as_ref().is_none_or(|t| t.enabled),
            schedule,
            project_id: d.project_id.clone(),
            provider: d.provider,
            model: d.model.clone(),
            access: d.access,
            same_thread: d.same_thread,
            thread_id: old.as_ref().filter(|t| t.project_id == d.project_id && t.provider == d.provider).and_then(|t| t.thread_id.clone()),
            next_run_at: None,
            last_run_at: old.as_ref().and_then(|t| t.last_run_at),
            last_status: old.as_ref().map(|t| t.last_status).unwrap_or_default(),
            last_error: old.as_ref().and_then(|t| t.last_error.clone()),
            run_count: old.as_ref().map(|t| t.run_count).unwrap_or(0),
        };
        task.reschedule(now_secs(), local_offset());
        match self.store.state.tasks.iter_mut().find(|t| t.id == id) {
            Some(t) => *t = task,
            None => self.store.state.tasks.push(task),
        }
        self.draft = None;
        self.persist();
    }

    /// Runs whatever has come due. Called from the app's clock.
    pub fn run_due_tasks(&mut self) -> Cmd<Msg> {
        let now = now_secs();
        let due: Vec<(String, Due)> = self.store.state.tasks.iter().map(|t| (t.id.clone(), t.due(now))).filter(|(_, d)| *d != Due::Wait).collect();
        if due.is_empty() {
            return Cmd::none();
        }
        let offset = local_offset();
        let mut started = vec![];
        for (id, due) in due {
            if due == Due::Run {
                started.push(self.run_task(&id));
            }
            if let Some(t) = self.store.state.tasks.iter_mut().find(|t| t.id == id) {
                t.reschedule(now, offset);
            }
        }
        self.persist();
        Cmd::batch(started)
    }

    fn run_task(&mut self, id: &str) -> Cmd<Msg> {
        let Some(task) = self.store.state.tasks.iter().find(|t| t.id == id).cloned() else { return Cmd::none() };
        // One run of a task at a time.
        if task.thread_id.as_ref().is_some_and(|t| self.running.contains_key(t)) {
            return Cmd::none();
        }
        let fail = |app: &mut App, why: &str| {
            if let Some(t) = app.store.state.tasks.iter_mut().find(|t| t.id == task.id) {
                (t.last_status, t.last_error, t.last_run_at) = (RunStatus::Failed, Some(why.to_owned()), Some(now_secs()));
            }
            app.persist();
            Cmd::none()
        };
        if self.project(&task.project_id).is_none() {
            return fail(self, "Its project was removed.");
        }
        let reuse = task.thread_id.clone().filter(|t| task.same_thread && self.thread(t).is_some());
        let thread_id = match reuse {
            Some(t) => t,
            None => match self.store.add_thread(&task.project_id, task.provider) {
                Ok(t) => t,
                Err(e) => return fail(self, &format!("{e:#}")),
            },
        };
        if let Some(t) = self.store.thread_mut(&thread_id) {
            (t.model, t.access) = (task.model.clone(), task.access);
            if t.messages.is_empty() {
                t.title = task.title.clone();
            }
        }
        if let Some(t) = self.store.state.tasks.iter_mut().find(|t| t.id == task.id) {
            (t.thread_id, t.last_status, t.last_error) = (Some(thread_id.clone()), RunStatus::Running, None);
            t.last_run_at = Some(now_secs());
            t.run_count += 1;
        }
        self.start_turn(thread_id, task.prompt.clone(), vec![])
    }

    pub fn task_stopped(&mut self, thread_id: &str, why: &str) {
        for task in self.store.state.tasks.iter_mut().filter(|t| t.last_status == RunStatus::Running && t.thread_id.as_deref() == Some(thread_id)) {
            (task.last_status, task.last_error) = (RunStatus::Failed, Some(why.to_owned()));
        }
    }

    /// Records how a task's run in `thread_id` ended.
    pub fn task_turn_ended(&mut self, thread_id: &str) {
        let error = self.thread(thread_id).and_then(|t| {
            let turn = t.messages.iter().rev().take_while(|m| !matches!(m, Message::User { .. }));
            turn.filter_map(|m| match m {
                Message::Error { text } => Some(text.clone()),
                _ => None,
            })
            .next()
        });
        for task in self.store.state.tasks.iter_mut().filter(|t| t.last_status == RunStatus::Running && t.thread_id.as_deref() == Some(thread_id)) {
            task.last_status = if error.is_some() { RunStatus::Failed } else { RunStatus::Succeeded };
            task.last_error = error.clone();
        }
    }

    pub fn s_tasks(&self, t: Tokens) -> Column<'_, Msg> {
        if let Some(d) = &self.draft {
            return column![self.task_form(t, d)];
        }
        let now = now_secs();
        let mut rows: Vec<El<'_>> = vec![];
        for task in &self.store.state.tasks {
            let project = self.project(&task.project_id).map(|p| p.name.clone()).unwrap_or_else(|| "missing project".into());
            let next = match task.next_run_at {
                Some(at) if task.enabled => format!("next {}", when_label(at, now, self.utc_offset)),
                _ => "paused".into(),
            };
            let (status, color) = match task.last_status {
                RunStatus::Never => ("Not run yet".to_owned(), t.muted_foreground),
                RunStatus::Running => ("Running…".to_owned(), t.primary_text),
                RunStatus::Succeeded => (format!("Succeeded {} ago", ago(task.last_run_at.unwrap_or(now))), t.muted_foreground),
                RunStatus::Failed => (format!("Failed: {}", ellipsize(task.last_error.as_deref().unwrap_or("unknown error"), 70)), t.error),
            };
            let id = task.id.clone();
            let about = column![
                text(task.title.clone()).size(t.s(13.5)),
                text(format!("{} · {project} · {next}", task.schedule.describe())).size(t.s(12.0)).color(t.muted_foreground),
                text(status).size(t.s(12.0)).color(color),
            ]
            .spacing(4)
            .width(Length::Fill);
            let mut actions = row![crate::settings_view::small_button(t, "Run now", Msg::Task(TaskMsg::RunNow(id.clone())), false)].spacing(8).align_y(Alignment::Center);
            if task.thread_id.as_ref().is_some_and(|x| self.thread(x).is_some()) {
                actions = actions.push(crate::settings_view::small_button(t, "Open", Msg::SelectThread(task.thread_id.clone().unwrap_or_default()), false));
            }
            let toggle = id.clone();
            let actions = actions
                .push(crate::settings_view::small_button(t, "Edit", Msg::Task(TaskMsg::Open(id.clone())), false))
                .push(crate::settings_view::small_button(t, "Delete", Msg::Task(TaskMsg::Delete(id)), true))
                .push(crate::settings_view::sw(t, task.enabled, move |on| Msg::Task(TaskMsg::Enable(toggle.clone(), on))));
            rows.push(container(row![provider_glyph(t, task.provider), about, actions].spacing(12).align_y(Alignment::Center)).padding([14, 16]).into());
        }
        if rows.is_empty() {
            rows.push(crate::settings_view::setting_row(t, "No scheduled tasks", "A task sends a prompt to an agent on a timetable, such as a morning summary of what changed.", space().into()));
        }
        let head = row![
            text("Tasks run while Polaris is open. A fixed time missed by more than 10 minutes waits for the next one.").size(t.s(12.0)).color(t.muted_foreground).width(Length::Fill),
            crate::settings_view::small_button(t, "New task", Msg::Task(TaskMsg::New), false),
        ]
        .spacing(16)
        .align_y(Alignment::Center);
        column![head, crate::settings_view::card(t, None, rows)]
    }

    fn task_form<'a>(&'a self, t: Tokens, d: &'a Draft) -> El<'a> {
        let edit = |e: Edit| Msg::Task(TaskMsg::Edit(e));
        let input = |hint: &str, value: &str, f: fn(String) -> Edit, width: u32| -> El<'a> {
            crate::fields::input(hint, value, move |v| Msg::Task(TaskMsg::Edit(f(v))), |i| {
                i.font(crate::uifont::current()).size(t.s(13.0)).padding([7, 10]).width(width).style(move |_, s| input_style(t, s))
            })
        };
        let prompt = text_editor(&d.prompt)
            .font(crate::uifont::current())
            .placeholder("What should the agent do?")
            .on_action(move |a| Msg::Task(TaskMsg::Edit(Edit::Prompt(a))))
            .height(120)
            .size(t.s(13.0))
            .padding(10)
            .style(move |_, _| text_editor::Style {
                background: t.sidebar_control.into(),
                border: iced::Border { color: crate::theme::edge(t.sidebar_control, t.input), width: 1.0, radius: 8.0.into() },
                placeholder: t.muted_foreground,
                value: t.foreground,
                selection: t.primary_subtle,
            });
        let prompt = crate::fields::editor(prompt, "task-prompt", &d.prompt, move |a| Msg::Task(TaskMsg::Edit(Edit::Prompt(a))));
        let projects: Vec<Choice> = self.store.state.projects.iter().filter(|p| !p.hidden).map(|p| Choice(p.id.clone(), p.name.clone())).collect();
        let project = projects.iter().find(|c| c.0 == d.project_id).cloned();
        let row_of = |label: &str, control: El<'a>| crate::settings_view::setting_row(t, label, "", control);
        let when: El<'a> = if d.fixed {
            let mut days = row![].spacing(4);
            for (i, name) in WEEKDAYS.iter().enumerate() {
                let on = d.weekdays.contains(&(i as u8));
                let ink = if on { t.primary_foreground } else { t.muted_foreground };
                days = days.push(button(text(*name).size(t.s(11.0)).color(ink)).on_press(edit(Edit::Weekday(i as u8))).padding([4, 7]).flat(Some(if on { t.primary } else { t.accent }), if on { t.primary_hover } else { t.border }, ink, 7.0));
            }
            column![
                row_of("Time (24-hour)", input("09:00", &d.time, Edit::Time, 90)),
                crate::settings_view::setting_row(t, "Days", "None picked means every day.", days.into()),
            ]
            .into()
        } else {
            row_of("Every", row![input("1", &d.every, Edit::Every, 80), ghost_pick(t, vec![Unit::Minutes, Unit::Hours, Unit::Days], Some(d.unit), move |u| edit(Edit::Unit(u)))].spacing(8).align_y(Alignment::Center).into())
        };
        let kinds = crate::pages::segmented(t, vec![("At a time".into(), d.fixed, edit(Edit::Fixed(true))), ("On an interval".into(), !d.fixed, edit(Edit::Fixed(false)))]);
        let fields = crate::settings_view::card(
            t,
            Some(if d.id.is_some() { "Edit task" } else { "New task" }),
            vec![
                row_of("Name", input("Morning summary", &d.title, Edit::Title, 320)),
                container(prompt).padding([14, 16]).into(),
                row_of("Project", ghost_pick(t, projects, project, move |c: Choice| edit(Edit::Project(c.0))).into()),
                row_of("Agent", row![provider_glyph(t, d.provider), ghost_pick(t, ProviderKind::ALL.to_vec(), Some(d.provider), move |p| edit(Edit::Provider(p)))].spacing(4).align_y(Alignment::Center).into()),
                crate::settings_view::setting_row(t, "Access", "Nobody is there to approve actions during a run.", ghost_pick(t, Access::ALL.to_vec(), Some(d.access), move |a| edit(Edit::Access(a))).into()),
                crate::settings_view::setting_row(t, "Keep one thread", "Continue the same conversation instead of opening a new thread each run.", crate::settings_view::sw(t, d.same_thread, move |v| Msg::Task(TaskMsg::Edit(Edit::SameThread(v))))),
                row_of("Schedule", kinds),
                when,
            ],
        );
        let error: El<'a> = match &d.error {
            Some(e) => text(e.clone()).size(t.s(12.0)).color(t.error).into(),
            None => space().into(),
        };
        let actions = row![container(error).width(Length::Fill), crate::settings_view::small_button(t, "Cancel", Msg::Task(TaskMsg::Cancel), false), crate::settings_view::small_button(t, "Save task", Msg::Task(TaskMsg::Save), false)]
            .spacing(10)
            .align_y(Alignment::Center);
        column![fields, actions].spacing(14).into()
    }
}
