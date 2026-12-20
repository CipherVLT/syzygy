//! Tweaks tab: one-click system setups (DNF speed, codecs, gaming, kernel, headers, …) with live
//! state. Every tweak asks for confirmation first; privileged ones run through pkexec.

use iced::widget::{column, container, row, scrollable, text};
use iced::{Background, Border, Element, Length, Task};
use syzygy_core::tweaks::{self, probe_all, Id, State as TweakState, Tweak, TWEAKS};

use crate::{Msg, State};

#[derive(Clone, Debug)]
pub enum TweaksMsg { Loaded(Vec<(Id, TweakState)>), Reload, Apply(Id) }

#[derive(Default)]
pub struct TweaksState {
    pub loaded: bool,
    loading: bool,
    states: Vec<(Id, TweakState)>,
}

impl TweaksState {
    pub fn needs_load(&self) -> bool { !self.loaded && !self.loading }

    fn get(&self, id: Id) -> Option<&TweakState> { self.states.iter().find(|(i, _)| *i == id).map(|(_, s)| s) }

    pub fn demo_seed(&mut self) {
        let s = |active: bool, available: bool, note: &str, warning: &str| TweakState { active, available, note: note.into(), warning: warning.into() };
        self.states = vec![
            (Id::DnfSpeed, s(false, true, "", "")),
            (Id::Codecs, s(true, true, "", "")),
            (Id::Gaming, s(true, true, "Missing: 7zip-standalone", "")),
            (Id::ProtonUp, s(true, true, "", "")),
            (Id::CachyOs, s(true, true, "Select it as default in the Kernels tab.", "")),
            (Id::NvidiaHeaders, s(false, true, "", "")),
            (Id::Zoolander, s(false, false, tweaks::ZOOLANDER_BLOCKER, "")),
        ];
        self.loaded = true;
    }
}

fn ckey(id: Id) -> String { format!("tweak:{id:?}") }

impl State {
    pub fn load_tweaks(&mut self) -> Task<Msg> {
        self.tweaks.loading = true;
        Task::perform(async { tokio::task::spawn_blocking(probe_all).await.unwrap_or_default() }, |s| Msg::Tweaks(TweaksMsg::Loaded(s)))
    }

    pub fn update_tweaks(&mut self, msg: TweaksMsg) -> Task<Msg> {
        match msg {
            TweaksMsg::Loaded(s) => { self.tweaks.states = s; self.tweaks.loaded = true; self.tweaks.loading = false; }
            TweaksMsg::Reload => return self.load_tweaks(),
            TweaksMsg::Apply(id) => {
                if self.running() { return Task::none(); }
                let Some(st) = self.tweaks.get(id).cloned() else { return Task::none() };
                if !st.available || (st.active && !st.incomplete()) { return Task::none(); }
                if self.confirm.as_deref() != Some(ckey(id).as_str()) { self.confirm = Some(ckey(id)); return Task::none(); }
                let t = tweaks::tweak(id);
                return self.start_run(format!("{}", t.title), vec![tweaks::command(id)]);
            }
        }
        Task::none()
    }

    fn tweak_card<'a>(&'a self, t: &'a Tweak, st: &'a TweakState) -> Element<'a, Msg> {
        let idle = !self.running();
        let (text_c, muted, accent) = (self.col("text"), self.col("muted"), self.col("accent"));
        let mut head = row![text(t.title).size(14).color(text_c), crate::spacer()].spacing(8).align_y(iced::Alignment::Center);
        if st.incomplete() { head = head.push(self.badge("incomplete", self.col("warning"))); }
        else if st.active { head = head.push(self.badge("active", self.col("success"))); }
        if tweaks::command(t.id).pkexec { head = head.push(self.badge("admin", self.col("warning"))); }

        let mut body = column![head, text(t.description).size(12).color(muted)].spacing(6);
        if !st.note.is_empty() {
            body = body.push(text(st.note.as_str()).size(11).color(if st.available { accent } else { self.col("warning") }));
        }
        let confirming = self.confirm.as_deref() == Some(ckey(t.id).as_str());
        let action: Element<'_, Msg> = if confirming {
            let mut c = column![].spacing(6);
            let mut msg = format!("Run “{}”? This changes system packages and asks for your password.", t.title);
            if !t.extra_confirm.is_empty() { msg += &format!(" {}", t.extra_confirm); }
            c = c.push(text(msg).size(12).color(self.col("warning")));
            if !st.warning.is_empty() { c = c.push(text(st.warning.as_str()).size(12).color(self.col("danger"))); }
            c.push(row![self.danger_button("Confirm", idle.then_some(Msg::Tweaks(TweaksMsg::Apply(t.id)))), self.ghost("Cancel", Some(Msg::CancelConfirm), self.col("subtext"))].spacing(8)).into()
        } else if !st.available {
            self.ghost(t.button, None, muted)
        } else if st.active && !st.incomplete() {
            self.ghost("Active", None, muted)
        } else {
            self.primary(if st.incomplete() { "Complete install" } else { t.button }, idle.then_some(Msg::Tweaks(TweaksMsg::Apply(t.id))))
        };
        body = body.push(action);

        let (surface, bd) = (self.col("surface"), self.col("border"));
        container(body).padding(14).width(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(surface)),
            border: Border { color: bd, width: 1.0, radius: 12.0.into() },
            ..Default::default()
        }).into()
    }

    pub fn tweaks_page(&self) -> Element<'_, Msg> {
        let s = &self.tweaks;
        let two = self.list_width() >= 720.0;
        let cards: Vec<Element<'_, Msg>> = TWEAKS.iter().filter_map(|t| s.get(t.id).map(|st| self.tweak_card(t, st))).collect();
        let mut grid = column![].spacing(12);
        let mut it = cards.into_iter();
        loop {
            let mut r = row![].spacing(12).align_y(iced::Alignment::Start);
            let mut n = 0;
            for _ in 0..(if two { 2 } else { 1 }) { if let Some(c) = it.next() { r = r.push(c); n += 1; } }
            if n == 0 { break; }
            if n == 1 && two { r = r.push(iced::widget::Space::new().width(Length::Fill)); }
            grid = grid.push(r);
        }
        let status = if s.loading && !s.loaded { "Checking what is already set up…".to_string() } else {
            let active = s.states.iter().filter(|(_, st)| st.active).count();
            format!("{} of {} tweaks active  ·  every tweak asks before it runs", active, TWEAKS.len()) };
        column![
            row![text(status).size(12).color(self.col("muted")), crate::spacer(), self.chip(crate::icons::Icon::Refresh, "Reload", Msg::Tweaks(TweaksMsg::Reload))].align_y(iced::Alignment::Center),
            scrollable(column![grid].padding(iced::Padding { top: 0.0, right: 16.0, bottom: 8.0, left: 4.0 })).height(Length::Fill).width(Length::Fill),
        ].spacing(10).height(Length::Fill).into()
    }
}
