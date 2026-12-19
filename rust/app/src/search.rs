//! Search tab: debounced RPM (dnf repoquery) + Flatpak search with Install / Remove.

use std::time::Duration;

use iced::widget::{column, row, scrollable, text};
use iced::{Element, Length, Task};
use syzygy_core::models::Package;
use syzygy_core::search::{search_flatpak, search_rpm};

use crate::{Msg, SourceFilter, State};

const DEBOUNCE: Duration = Duration::from_millis(400);
const MIN_QUERY: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusFilter { Any, Installed, NotInstalled }

pub struct SearchState {
    pub query: String,
    pub source: SourceFilter,
    pub status: StatusFilter,
    request: u64,
    pending: u8,
    results: Vec<Package>,
    searched: String,
}

impl Default for SearchState {
    fn default() -> Self {
        Self { query: String::new(), source: SourceFilter::All, status: StatusFilter::Any, request: 0, pending: 0, results: vec![], searched: String::new() }
    }
}

impl State {
    pub fn update_search(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::SearchInput(q) => {
                self.search.query = q;
                self.search.request += 1;
                let id = self.search.request;
                return Task::perform(async move { tokio::time::sleep(DEBOUNCE).await; id }, Msg::SearchDebounce);
            }
            Msg::SearchDebounce(id) if id == self.search.request => return self.search_now(),
            Msg::SearchNow => return self.search_now(),
            Msg::SearchSource(s) => {
                self.search.source = s;
                return self.search_now();
            }
            Msg::SearchStatus(s) => self.search.status = s,
            Msg::SearchDone(id, source, packages) if id == self.search.request => {
                self.search.pending = self.search.pending.saturating_sub(1);
                self.search.results.retain(|p| (p.source == syzygy_core::models::Source::Flatpak) != (source == "flatpak"));
                self.search.results.extend(packages);
                let q = self.search.searched.clone();
                self.search.results = syzygy_core::search::rank(std::mem::take(&mut self.search.results), &q);
            }
            _ => {}
        }
        Task::none()
    }

    fn search_now(&mut self) -> Task<Msg> {
        let q = self.search.query.trim().to_string();
        self.search.request += 1;
        let id = self.search.request;
        self.search.results.clear();
        self.search.searched = q.clone();
        if q.chars().count() < MIN_QUERY {
            self.search.pending = 0;
            return Task::none();
        }
        let mut tasks = vec![];
        let (rpm, fp) = (self.search.source != SourceFilter::Flatpak, self.search.source != SourceFilter::Rpm);
        self.search.pending = rpm as u8 + fp as u8;
        if rpm {
            let q = q.clone();
            tasks.push(Task::perform(
                async move { tokio::task::spawn_blocking(move || search_rpm(&q, 80)).await.unwrap_or_default() },
                move |p| Msg::SearchDone(id, "rpm", p),
            ));
        }
        if fp {
            tasks.push(Task::perform(
                async move { tokio::task::spawn_blocking(move || search_flatpak(&q, 60)).await.unwrap_or_default() },
                move |p| Msg::SearchDone(id, "flatpak", p),
            ));
        }
        Task::batch(tasks)
    }

    pub fn search_page(&self) -> Element<'_, Msg> {
        let s = &self.search;
        let controls = row![
            self.input("Search packages and apps…  (Enter to search now)", &s.query, Msg::SearchInput).on_submit(Msg::SearchNow).width(Length::Fill),
            self.segmented(&[(SourceFilter::All, "All"), (SourceFilter::Rpm, "RPM"), (SourceFilter::Flatpak, "Flatpak")], s.source, Msg::SearchSource),
            self.segmented(&[(StatusFilter::Any, "Any"), (StatusFilter::Installed, "Installed"), (StatusFilter::NotInstalled, "Not installed")], s.status, Msg::SearchStatus),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center);

        let shown: Vec<&Package> = s.results.iter().filter(|p| match s.status {
            StatusFilter::Any => true,
            StatusFilter::Installed => p.installed,
            StatusFilter::NotInstalled => !p.installed,
        }).collect();
        let (muted, text_c) = (self.col("muted"), self.col("text"));
        let status = if s.searched.chars().count() < MIN_QUERY {
            "Type at least two characters to search Fedora repos, COPR and Flatpak remotes.".to_string()
        } else if s.pending > 0 {
            format!("Searching for “{}”…  {} so far", s.searched, shown.len())
        } else if shown.is_empty() {
            format!("No packages found for “{}”.", s.searched)
        } else {
            format!("{} results for “{}”", shown.len(), s.searched)
        };

        let mut list = column![].spacing(4);
        for p in shown {
            list = list.push(self.package_row(p, None, true));
        }
        column![controls, text(status).size(12).color(if s.pending > 0 { text_c } else { muted }), scrollable(list.padding([0, 8])).height(Length::Fill).width(Length::Fill)]
            .spacing(10)
            .height(Length::Fill)
            .into()
    }
}
