//! Command lists share geometry for painting, focus traversal and hit testing.
use super::{design::*, *};
use crate::{user_data::Appearance, BrowserShortcut as Shortcut, UserProfileStore};

/// Destinations in the native menu stack.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Page {
    #[default]
    Menu,
    Context(u64),
    Bookmarks,
    History,
    Downloads,
    Settings,
    General,
    Appearance,
    Privacy,
    Performance,
    About,
    Profile,
    ClearHistory,
    Bookmark,
    Shortcuts,
}

/// Only enabled rows carry a command. Context actions use stable IDs.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Command {
    Open(Page),
    Shortcut(Shortcut),
    Window(bool),
    Visit(String),
    Dismiss,
    Pin(u64),
    Duplicate(u64),
    CloseOthers(u64),
    CloseRight(u64),
    Close(u64),
    SetTheme(Appearance),
    Search(crate::SearchEngine),
    Restore,
    Home(bool),
    ForgetHistory,
    Reclaim,
    ClearDownloads,
    DownloadStart(String),
    DownloadPause(u64),
    DownloadResume(u64),
    DownloadCancel(u64),
    DownloadRetry(u64),
    DownloadOpen(u64),
    DownloadReveal(u64),
    ImportBookmarksHtml,
    ExportBookmarksHtml,
    ToggleHttpsOnly,
    Toggle3pCookies,
    ToggleReferrerTrim,
    ToggleStripTracking,
    ToggleAbpvn,
    ToggleMemorySaver,
    ClearAllData,
    ToggleSidebar,
}

#[derive(Clone, Debug)]
struct Row {
    icon: Icon,
    name: String,
    hint: String,
    action: Option<Command>,
    group: bool,
}
#[derive(Clone, Debug, Default)]
pub(crate) struct Panel {
    pub page: Page,
    title: String,
    subtitle: String,
    rows: Vec<Row>,
    current: Option<usize>,
    first: usize,
    pub anchor: f32,
}

impl Panel {
    fn add(
        &mut self,
        icon: Icon,
        label: impl Into<String>,
        hint: impl Into<String>,
        action: Option<Command>,
    ) {
        self.rows.push(Row {
            icon,
            name: label.into(),
            hint: hint.into(),
            action,
            group: false,
        });
    }
    fn group(&mut self) {
        if let Some(last) = self.rows.last_mut() {
            last.group = true;
        }
    }
    fn link(&mut self, icon: Icon, label: &str, hint: &str, page: Page) {
        self.add(icon, label, hint, Some(Command::Open(page)));
    }
    fn key(&mut self, icon: Icon, label: &str, hint: &str, key: Shortcut) {
        self.add(icon, label, hint, Some(Command::Shortcut(key)));
    }
    pub fn build(
        &mut self,
        page: Page,
        profile: &UserProfileStore,
        tabs: &[TabUiInfo],
        active: usize,
        can_restore: bool,
    ) {
        use Command::*;
        use Page::*;
        let anchor = self.anchor;
        *self = Self {
            page,
            anchor,
            ..Self::default()
        };
        let settings = &profile.settings;
        let current = tabs.get(active);
        let enabled = |b| if b { "On" } else { "Off" };
        let (title, desc) = match page {
            Menu => {
                self.key(
                    Icon::Plus,
                    "New tab",
                    "Ctrl+T",
                    crate::BrowserShortcut::NewTab,
                );
                self.add(Icon::Window, "New window", "Ctrl+N", Some(Window(false)));
                self.add(
                    Icon::Private,
                    "New private window",
                    "Ctrl+Shift+N",
                    Some(Window(true)),
                );
                self.group();
                self.link(Icon::History, "History", "Ctrl+H", History);
                self.link(Icon::Download, "Downloads", "Ctrl+J", Downloads);
                self.link(Icon::Bookmark, "Bookmarks", "Ctrl+Shift+O", Bookmarks);
                self.group();
                self.key(
                    Icon::ZoomIn,
                    "Zoom in",
                    "Ctrl++",
                    crate::BrowserShortcut::ZoomIn,
                );
                self.key(
                    Icon::ZoomOut,
                    "Zoom out",
                    "Ctrl+−",
                    crate::BrowserShortcut::ZoomOut,
                );
                self.key(
                    Icon::Restore,
                    "Reset zoom",
                    &format!("{}%", settings.zoom_pct),
                    crate::BrowserShortcut::ResetZoom,
                );
                self.key(
                    Icon::Search,
                    "Find in page",
                    "Ctrl+F",
                    crate::BrowserShortcut::FindInPage,
                );
                self.key(
                    Icon::More,
                    "Developer tools",
                    "F12",
                    crate::BrowserShortcut::ToggleDevTools,
                );
                self.group();
                self.link(Icon::Settings, "Settings", "Ctrl+,", Settings);
                self.link(Icon::More, "About Helix", "", About);
                ("", "")
            }
            Context(id) => {
                if let Some((i, t)) = tabs.iter().enumerate().find(|(_, t)| t.id == id) {
                    self.add(
                        Icon::Pin,
                        if t.pinned { "Unpin tab" } else { "Pin tab" },
                        "",
                        Some(Pin(id)),
                    );
                    self.add(Icon::Copy, "Duplicate tab", "", Some(Duplicate(id)));
                    self.add(
                        Icon::History,
                        "Reopen closed tab",
                        "Ctrl+Shift+T",
                        can_restore
                            .then_some(Command::Shortcut(crate::BrowserShortcut::RestoreClosedTab)),
                    );
                    self.group();
                    self.add(
                        Icon::Tab,
                        "Close other tabs",
                        "",
                        tabs.iter()
                            .any(|t| !t.pinned && t.id != id)
                            .then_some(CloseOthers(id)),
                    );
                    self.add(
                        Icon::ChevronRight,
                        "Close tabs to the right",
                        "",
                        tabs[i + 1..]
                            .iter()
                            .any(|t| !t.pinned)
                            .then_some(CloseRight(id)),
                    );
                    self.add(Icon::Close, "Close tab", "", Some(Close(id)));
                }
                ("", "")
            }
            Bookmark => {
                self.link(Icon::Bookmark, "All bookmarks", "Ctrl+Shift+O", Bookmarks);
                self.key(
                    Icon::StarFilled,
                    "Toggle bookmark",
                    "Ctrl+D",
                    crate::BrowserShortcut::ToggleBookmark,
                );
                ("Bookmarks", current.map_or("", |t| t.title.as_str()))
            }
            Bookmarks => {
                self.key(
                    Icon::Folder,
                    "Bookmarks bar",
                    enabled(settings.bookmarks_bar),
                    crate::BrowserShortcut::ToggleBookmarksBar,
                );
                self.add(
                    Icon::Download,
                    "Import bookmarks HTML...",
                    "Brave/Chrome/Firefox",
                    Some(ImportBookmarksHtml),
                );
                self.add(
                    Icon::Copy,
                    "Export bookmarks HTML",
                    "Downloads",
                    Some(ExportBookmarksHtml),
                );
                self.group();
                for t in profile.bookmarks.list().iter().rev() {
                    self.add(
                        Icon::Bookmark,
                        if t.title.is_empty() { &t.url } else { &t.title },
                        "",
                        Some(Visit(t.url.clone())),
                    );
                }
                (
                    "Bookmarks",
                    if profile.bookmarks.is_empty() {
                        "Use Ctrl+D to save a page."
                    } else {
                        "Saved pages"
                    },
                )
            }
            History => {
                if !profile.history.is_empty() {
                    self.link(Icon::Trash, "Clear browsing history", "", ClearHistory);
                    self.group();
                }
                for t in profile.history.list().iter().rev() {
                    self.add(
                        Icon::History,
                        if t.title.is_empty() { &t.url } else { &t.title },
                        "",
                        Some(Visit(t.url.clone())),
                    );
                }
                (
                    "History",
                    if profile.private_mode {
                        "Private visits are never recorded."
                    } else if profile.history.is_empty() {
                        "No recent visits."
                    } else {
                        "Recent visits"
                    },
                )
            }
            Downloads => {
                if !profile.downloads.is_empty() {
                    self.add(
                        Icon::Trash,
                        "Clear finished entries",
                        "",
                        Some(ClearDownloads),
                    );
                    self.group();
                }
                for d in profile.downloads.list().iter().rev() {
                    let action = match d.state {
                        crate::DownloadState::Completed => Some(DownloadOpen(d.id)),
                        crate::DownloadState::Active => Some(DownloadCancel(d.id)),
                        crate::DownloadState::Failed | crate::DownloadState::Cancelled => {
                            Some(DownloadRetry(d.id))
                        }
                    };
                    let hint = match d.state {
                        crate::DownloadState::Completed => "Open",
                        crate::DownloadState::Active => "Cancel",
                        crate::DownloadState::Failed | crate::DownloadState::Cancelled => "Retry",
                    };
                    self.add(Icon::Download, &d.filename, hint, action);
                    if d.state == crate::DownloadState::Completed {
                        self.add(
                            Icon::Folder,
                            format!("Reveal: {}", d.filename),
                            "Explorer",
                            Some(DownloadReveal(d.id)),
                        );
                    }
                }
                (
                    "Downloads",
                    if profile.downloads.is_empty() {
                        "No downloads in this session."
                    } else {
                        "Download records"
                    },
                )
            }
            Settings => {
                self.link(Icon::Globe, "General", "Search and startup", General);
                self.link(
                    Icon::Window,
                    "Appearance",
                    format!("{:?}", settings.theme).as_str(),
                    Appearance,
                );
                self.link(Icon::Lock, "Privacy and security", "", Privacy);
                self.link(Icon::Download, "Downloads", "", Downloads);
                self.link(Icon::Tab, "Performance", "", Performance);
                self.group();
                self.link(
                    Icon::Folder,
                    "Profile",
                    if profile.private_mode {
                        "Private"
                    } else {
                        "Local"
                    },
                    Profile,
                );
                self.link(Icon::Info, "About Helix", "", About);
                (
                    "Settings",
                    if profile.private_mode {
                        "Changes last for this private window."
                    } else {
                        "Preferences for this profile"
                    },
                )
            }
            General => {
                for (engine, name) in crate::SearchEngine::all().iter().zip([
                    "Brave Search",
                    "DuckDuckGo",
                    "Google",
                    "Bing",
                    "Startpage",
                ]) {
                    self.add(
                        if settings.search_engine == *engine {
                            Icon::Check
                        } else {
                            Icon::Search
                        },
                        name,
                        if settings.search_engine == *engine {
                            "Default"
                        } else {
                            ""
                        },
                        Some(Search(*engine)),
                    );
                }
                self.group();
                self.add(
                    Icon::History,
                    "Restore previous session",
                    enabled(settings.restore_session),
                    (!profile.private_mode).then_some(Restore),
                );
                self.add(
                    Icon::Globe,
                    "Use current page at startup",
                    "",
                    current
                        .filter(|t| {
                            crate::user_data::valid_homepage(&t.url) && !profile.private_mode
                        })
                        .map(|_| Home(true)),
                );
                self.add(
                    Icon::Tab,
                    "Start with a new tab",
                    "",
                    (!profile.private_mode).then_some(Home(false)),
                );
                self.add(Icon::Info, &settings.homepage, "", None);
                ("General", "Choose your search engine and startup page.")
            }
            Appearance => {
                for (choice, name) in [
                    (crate::user_data::Appearance::System, "Follow system"),
                    (crate::user_data::Appearance::Dark, "Dark"),
                    (crate::user_data::Appearance::Light, "Light"),
                ] {
                    let on = settings.theme == choice;
                    self.add(
                        if on { Icon::Check } else { Icon::Window },
                        name,
                        if on { "Selected" } else { "" },
                        Some(SetTheme(choice)),
                    );
                }
                self.group();
                self.key(
                    Icon::Bookmark,
                    "Bookmarks bar",
                    enabled(settings.bookmarks_bar),
                    crate::BrowserShortcut::ToggleBookmarksBar,
                );
                ("Appearance", "Theme applies to browser controls only.")
            }
            Privacy => {
                self.key(
                    Icon::Shield,
                    "Helix Shields",
                    "Alt+S",
                    crate::BrowserShortcut::ToggleShieldsPanel,
                );
                self.add(Icon::Shield, "Toggle HTTPS-Only", "", Some(ToggleHttpsOnly));
                self.add(
                    Icon::Shield,
                    "Toggle Block 3P Cookies",
                    "",
                    Some(Toggle3pCookies),
                );
                self.add(
                    Icon::Shield,
                    "Toggle Referrer Trimming",
                    "",
                    Some(ToggleReferrerTrim),
                );
                self.add(
                    Icon::Shield,
                    "Toggle Strip Tracking Params",
                    "",
                    Some(ToggleStripTracking),
                );
                self.add(
                    Icon::Shield,
                    "Toggle ABPVN (Vietnamese)",
                    "",
                    Some(ToggleAbpvn),
                );
                self.group();
                self.add(
                    Icon::Tab,
                    "Toggle Sidebar",
                    "Ctrl+Shift+E",
                    Some(ToggleSidebar),
                );
                self.link(Icon::Info, "Keyboard shortcuts", "", Shortcuts);
                self.add(
                    Icon::Private,
                    "New private window",
                    "Ctrl+Shift+N",
                    Some(Window(true)),
                );
                self.link(
                    Icon::Trash,
                    "Clear browsing data",
                    "Ctrl+Shift+Del",
                    ClearHistory,
                );
                (
                    "Privacy and security",
                    "Manage protection, filters, and local data.",
                )
            }
            Shortcuts => {
                for (k, desc) in crate::chrome::settings_panel::KEYBOARD_SHORTCUTS {
                    self.add(Icon::Info, *desc, *k, None);
                }
                ("Keyboard shortcuts", "Built-in browser shortcuts")
            }
            Profile => {
                self.add(
                    Icon::Folder,
                    if profile.private_mode {
                        "Temporary storage".into()
                    } else {
                        profile.profile_dir.display().to_string()
                    },
                    "",
                    None,
                );
                self.add(Icon::Private, "New private window", "", Some(Window(true)));
                (
                    "Profile",
                    if profile.private_mode {
                        "Browsing history stays off."
                    } else {
                        "Local profile folder"
                    },
                )
            }
            ClearHistory => {
                self.add(Icon::Trash, "Delete history", "", Some(ForgetHistory));
                self.add(
                    Icon::Trash,
                    "Clear history, downloads & cache",
                    "All time",
                    Some(ClearAllData),
                );
                self.link(Icon::Back, "Cancel", "", History);
                (
                    "Clear browsing data?",
                    "Bookmarks and saved files on disk are kept.",
                )
            }
            Performance => {
                self.add(
                    Icon::Check,
                    "Memory Saver (background tab discard)",
                    enabled(settings.memory_saver_enabled),
                    Some(ToggleMemorySaver),
                );
                self.add(Icon::Trash, "Clear network cache", "", Some(Reclaim));
                ("Performance", "Manage RAM savings and cached resources.")
            }
            About => {
                self.add(
                    Icon::Helix,
                    "Helix Browser",
                    env!("CARGO_PKG_VERSION"),
                    None,
                );
                self.add(Icon::Globe, "Servo", "0.9.0", None);
                self.add(
                    Icon::Window,
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    None,
                );
                self.add(
                    Icon::Info,
                    "Build",
                    if cfg!(debug_assertions) {
                        "Debug"
                    } else {
                        "Release"
                    },
                    None,
                );
                ("About Helix", "Phase 16  ·  Internal preview")
            }
        };
        self.title = title.into();
        self.subtitle = desc.into();
    }
    pub fn back(&self) -> Option<Page> {
        use Page::*;
        match self.page {
            General | Appearance | Privacy | Performance | Profile => Some(Settings),
            ClearHistory => Some(History),
            Menu | Context(_) | Bookmark => None,
            _ => Some(Menu),
        }
    }
    fn header(&self) -> f32 {
        if self.title.is_empty() {
            8.
        } else {
            76.
        }
    }
    fn step(row: &Row) -> f32 {
        ROW_HEIGHT + if row.group { 9. } else { 0. }
    }
    pub fn rect(&self, w: f32, h: f32) -> UiRect {
        let width = if self.title.is_empty() {
            288_f32
        } else {
            392_f32
        }
        .min(w - 16.);
        let y = if matches!(self.page, Page::Context(_)) {
            TAB_BAR_HEIGHT
        } else {
            DEFAULT_CHROME_HEIGHT + 4.
        };
        let height =
            (self.header() + 8. + self.rows.iter().map(Self::step).sum::<f32>()).min(h - y - 8.);
        let x = if matches!(self.page, Page::Context(_)) {
            self.anchor.min(w - width - 8.).max(8.)
        } else {
            w - width - 8.
        };
        UiRect::new(x, y, width, height)
    }
    fn visible(&self, r: UiRect) -> impl Iterator<Item = (usize, &Row, UiRect)> {
        let mut y = r.y + self.header();
        self.rows
            .iter()
            .enumerate()
            .skip(self.first)
            .map(move |(i, row)| {
                let rect = UiRect::new(r.x + 7., y, r.w - 14., ROW_HEIGHT);
                y += Self::step(row);
                (i, row, rect)
            })
            .take_while(move |(_, _, q)| q.y + q.h <= r.y + r.h - 4.)
    }
    pub fn hit(&self, w: f32, h: f32, x: f32, y: f32) -> Option<ChromeHitTarget> {
        let r = self.rect(w, h);
        if !r.contains(x, y) {
            return None;
        }
        if !self.title.is_empty() && y < r.y + 52. && x > r.x + r.w - 46. {
            return Some(ChromeHitTarget::Row(usize::MAX));
        }
        for (i, row, q) in self.visible(r) {
            if q.contains(x, y) && row.action.is_some() {
                return Some(ChromeHitTarget::Row(i));
            }
        }
        Some(ChromeHitTarget::PanelBody)
    }
    pub fn activate(&self, i: usize) -> Option<ChromeAction> {
        if i == usize::MAX {
            return Some(ChromeAction::Run(
                self.back().map_or(Command::Dismiss, Command::Open),
            ));
        }
        self.rows.get(i)?.action.clone().map(ChromeAction::Run)
    }
    pub fn selected(&self) -> Option<ChromeAction> {
        self.activate(self.current?)
    }
    pub fn scroll(&mut self, down: bool, w: f32, h: f32) {
        if down {
            if self
                .visible(self.rect(w, h))
                .last()
                .is_some_and(|(i, _, _)| i + 1 < self.rows.len())
            {
                self.first += 1;
            }
        } else {
            self.first = self.first.saturating_sub(1);
        }
        self.current = None;
    }
    pub fn step_focus(&mut self, down: bool, w: f32, h: f32) {
        let n = self.rows.len();
        let mut i = self
            .current
            .unwrap_or(if down { n.saturating_sub(1) } else { 0 });
        for _ in 0..n {
            i = if down { (i + 1) % n } else { (i + n - 1) % n };
            if self.rows[i].action.is_some() {
                self.current = Some(i);
                self.first = self.first.min(i);
                let r = self.rect(w, h);
                if !self.visible(r).any(|(j, _, _)| j == i) {
                    self.first = i;
                    let mut left = r.h - self.header() - ROW_HEIGHT - 8.;
                    while self.first > 0 && left >= Self::step(&self.rows[self.first - 1]) {
                        self.first -= 1;
                        left -= Self::step(&self.rows[self.first]);
                    }
                }
                break;
            }
        }
    }
    pub fn paint(&self, c: &mut Canvas<'_>, w: f32, h: f32, hover: Option<ChromeHitTarget>) {
        let p = c.p;
        let r = self.rect(w, h);
        c.rect(r, p.border);
        c.rect(
            UiRect::new(r.x + 1., r.y + 1., r.w - 2., r.h - 2.),
            p.elevated,
        );
        if !self.title.is_empty() {
            c.text(
                &self.title,
                UiRect::new(r.x + 20., r.y + 10., r.w - 72., 31.),
                TITLE_TEXT,
                SEMIBOLD,
                p.text,
            );
            c.text(
                &self.subtitle,
                UiRect::new(r.x + 20., r.y + 41., r.w - 36., 23.),
                MENU_TEXT,
                REGULAR,
                p.secondary,
            );
            let close = UiRect::new(r.x + r.w - 42., r.y + 12., 32., 32.);
            if hover == Some(ChromeHitTarget::Row(usize::MAX)) {
                c.round(close, RADIUS_SM, p.hover);
            }
            c.icon(
                if self.back().is_some() {
                    Icon::Back
                } else {
                    Icon::Close
                },
                close,
                p.secondary,
            );
        }
        let mut end = 0;
        for (i, row, q) in self.visible(r) {
            end = i + 1;
            let focus = self.current == Some(i);
            let hot = hover == Some(ChromeHitTarget::Row(i));
            if hot || focus {
                c.round(q, RADIUS_SM, if focus { p.selected } else { p.hover });
            }
            let color = if row.action.is_none() {
                p.muted
            } else if focus {
                p.accent
            } else {
                p.text
            };
            c.icon(
                row.icon,
                UiRect::new(q.x + 4., q.y, 32., q.h),
                if focus || matches!(row.icon, Icon::Check | Icon::Helix) {
                    p.accent
                } else {
                    p.secondary
                },
            );
            let hint = c.measure(&row.hint, MENU_TEXT, REGULAR);
            let size = if self.title.is_empty() {
                MENU_TEXT
            } else {
                BODY_TEXT
            };
            c.text(
                &row.name,
                UiRect::new(q.x + 42., q.y, q.w - 60. - hint, q.h),
                size,
                REGULAR,
                color,
            );
            c.text(
                &row.hint,
                UiRect::new(q.x + q.w - hint - 12., q.y, hint + 4., q.h),
                MENU_TEXT,
                REGULAR,
                p.secondary,
            );
            if row.group && q.y + q.h + 5. < r.y + r.h {
                c.rect(
                    UiRect::new(q.x + 8., q.y + q.h + 4., q.w - 16., 1.),
                    p.border,
                );
            }
        }
        if self.first > 0 || end < self.rows.len() {
            let track = r.h - self.header() - 8.;
            let step = track / self.rows.len().max(1) as f32;
            c.round(
                UiRect::new(
                    r.x + r.w - 5.,
                    r.y + self.header() + step * self.first as f32,
                    3.,
                    (step * end.saturating_sub(self.first) as f32).max(5.),
                ),
                1.5,
                p.muted,
            );
        }
    }
}
