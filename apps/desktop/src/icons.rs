use rune::Icon;

/// Unified 16x16 icon set with a consistent 1.5 stroke weight across the entire app.
pub static CREST: Icon = Icon {
    name: "ol-crest",
    view: 16.0,
    body: r#"<path d="M2.2 4.2C4.4 3.4 6.5 3.6 8 4.6C9.5 3.6 11.6 3.4 13.8 4.2V12.6C11.6 11.8 9.5 12 8 13C6.5 12 4.4 11.8 2.2 12.6V4.2Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" fill="none"/><path d="M8 4.6V13" stroke="currentColor" stroke-width="1.5"/>"#,
};

pub static HEADPHONES: Icon = Icon {
    name: "ol-headphones",
    view: 16.0,
    body: r#"<path d="M2.5 9.2V8A5.5 5.5 0 0 1 13.5 8V9.2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/><rect x="2" y="8.8" width="2.8" height="4.4" rx="1.2" stroke="currentColor" stroke-width="1.5" fill="none"/><rect x="11.2" y="8.8" width="2.8" height="4.4" rx="1.2" stroke="currentColor" stroke-width="1.5" fill="none"/>"#,
};

pub static LIBRARY: Icon = Icon {
    name: "ol-library",
    view: 16.0,
    body: r#"<path d="M2.8 3V13M6 3V13M9.2 3.5L11.6 12.8M13.4 4V13" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static LAYERS: Icon = Icon {
    name: "ol-layers",
    view: 16.0,
    body: r#"<path d="M8 2.5L13.5 5.5L8 8.5L2.5 5.5L8 2.5Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" fill="none"/><path d="M2.5 8.5L8 11.5L13.5 8.5M2.5 11.2L8 14L13.5 11.2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static STATS: Icon = Icon {
    name: "ol-stats",
    view: 16.0,
    body: r#"<path d="M2.5 13H13.5M4.2 13V8.6M8 13V4.4M11.8 13V6.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static SLIDERS: Icon = Icon {
    name: "ol-sliders",
    view: 16.0,
    body: r#"<path d="M2.5 4.8H13.5M2.5 11.2H13.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="5.8" cy="4.8" r="1.7" fill="currentColor"/><circle cx="10.4" cy="11.2" r="1.7" fill="currentColor"/>"#,
};

pub static PLAY: Icon = Icon {
    name: "ol-play",
    view: 16.0,
    body: r#"<path d="M4.6 3.1L12.9 8L4.6 12.9V3.1Z" fill="currentColor"/>"#,
};

pub static PAUSE: Icon = Icon {
    name: "ol-pause",
    view: 16.0,
    body: r#"<rect x="4" y="3.2" width="2.8" height="9.6" rx="0.8" fill="currentColor"/><rect x="9.2" y="3.2" width="2.8" height="9.6" rx="0.8" fill="currentColor"/>"#,
};

pub static SKIP_BACK: Icon = Icon {
    name: "ol-skip-back",
    view: 16.0,
    body: r#"<path d="M5.2 4.6A4.8 4.8 0 1 1 3.4 8.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/><path d="M5.4 2.5L3.1 4.8L5.8 5.9" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static SKIP_FWD: Icon = Icon {
    name: "ol-skip-fwd",
    view: 16.0,
    body: r#"<path d="M10.8 4.6A4.8 4.8 0 1 0 12.6 8.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/><path d="M10.6 2.5L12.9 4.8L10.2 5.9" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static PREV_CH: Icon = Icon {
    name: "ol-prev-ch",
    view: 16.0,
    body: r#"<rect x="3.2" y="3.6" width="1.5" height="8.8" rx="0.6" fill="currentColor"/><path d="M12.4 3.8L6.2 8L12.4 12.2V3.8Z" fill="currentColor"/>"#,
};

pub static NEXT_CH: Icon = Icon {
    name: "ol-next-ch",
    view: 16.0,
    body: r#"<rect x="11.3" y="3.6" width="1.5" height="8.8" rx="0.6" fill="currentColor"/><path d="M3.6 3.8L9.8 8L3.6 12.2V3.8Z" fill="currentColor"/>"#,
};

pub static MOON: Icon = Icon {
    name: "ol-moon",
    view: 16.0,
    body: r#"<path d="M12.6 10.1A5.2 5.2 0 0 1 5.9 3.4A5.4 5.4 0 1 0 12.6 10.1Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" fill="none"/>"#,
};

pub static BOOKMARK: Icon = Icon {
    name: "ol-bookmark",
    view: 16.0,
    body: r#"<path d="M4.2 2.8H11.8V13.4L8 10.6L4.2 13.4V2.8Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" fill="none"/>"#,
};

pub static VOLUME: Icon = Icon {
    name: "ol-volume",
    view: 16.0,
    body: r#"<path d="M2.6 6.2H5.2L8.4 3.6V12.4L5.2 9.8H2.6V6.2Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" fill="none"/><path d="M10.7 5.8C11.6 6.6 11.6 9.4 10.7 10.2M12.4 4.2C14 5.8 14 10.2 12.4 11.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/>"#,
};

pub static VOLUME_MUTE: Icon = Icon {
    name: "ol-volume-mute",
    view: 16.0,
    body: r#"<path d="M2.6 6.2H5.2L8.4 3.6V12.4L5.2 9.8H2.6V6.2Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" fill="none"/><path d="M10.6 6L13.8 10M13.8 6L10.6 10" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static SEARCH: Icon = Icon {
    name: "ol-search",
    view: 16.0,
    body: r#"<circle cx="7.1" cy="7.1" r="4.1" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M10.3 10.3L13.3 13.3" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static GRID: Icon = Icon {
    name: "ol-grid",
    view: 16.0,
    body: r#"<rect x="2.6" y="2.6" width="4.4" height="4.4" rx="1" stroke="currentColor" stroke-width="1.5" fill="none"/><rect x="9" y="2.6" width="4.4" height="4.4" rx="1" stroke="currentColor" stroke-width="1.5" fill="none"/><rect x="2.6" y="9" width="4.4" height="4.4" rx="1" stroke="currentColor" stroke-width="1.5" fill="none"/><rect x="9" y="9" width="4.4" height="4.4" rx="1" stroke="currentColor" stroke-width="1.5" fill="none"/>"#,
};

pub static LIST: Icon = Icon {
    name: "ol-list",
    view: 16.0,
    body: r#"<path d="M5.2 4.4H13.4M5.2 8H13.4M5.2 11.6H13.4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><circle cx="2.9" cy="4.4" r="0.9" fill="currentColor"/><circle cx="2.9" cy="8" r="0.9" fill="currentColor"/><circle cx="2.9" cy="11.6" r="0.9" fill="currentColor"/>"#,
};

pub static REFRESH: Icon = Icon {
    name: "ol-refresh",
    view: 16.0,
    body: r#"<path d="M12.6 8A4.6 4.6 0 1 1 11.1 4.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/><path d="M11.6 2.4V5.1H8.9" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static CHECK: Icon = Icon {
    name: "ol-check",
    view: 16.0,
    body: r#"<path d="M3.4 8.3L6.6 11.4L12.8 4.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static SIDEBAR: Icon = Icon {
    name: "ol-sidebar",
    view: 16.0,
    body: r#"<rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.6" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M6 2.8V13.2" stroke="currentColor" stroke-width="1.5"/>"#,
};

pub static INSPECTOR: Icon = Icon {
    name: "ol-inspector",
    view: 16.0,
    body: r#"<rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.6" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M10 2.8V13.2" stroke="currentColor" stroke-width="1.5"/>"#,
};

pub static CHEVRON_LEFT: Icon = Icon {
    name: "ol-chevron-left",
    view: 16.0,
    body: r#"<path d="M10 3.4L5.6 8L10 12.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static TRASH: Icon = Icon {
    name: "ol-trash",
    view: 16.0,
    body: r#"<path d="M3.2 4.6H12.8M6 4.6V3.2H10V4.6M4.8 4.6L5.4 13H10.6L11.2 4.6" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static SERVER: Icon = Icon {
    name: "ol-server",
    view: 16.0,
    body: r#"<rect x="2.6" y="3" width="10.8" height="4.2" rx="1.2" stroke="currentColor" stroke-width="1.5" fill="none"/><rect x="2.6" y="8.8" width="10.8" height="4.2" rx="1.2" stroke="currentColor" stroke-width="1.5" fill="none"/><circle cx="5.2" cy="5.1" r="0.8" fill="currentColor"/><circle cx="5.2" cy="10.9" r="0.8" fill="currentColor"/>"#,
};

pub static BOOK_OPEN: Icon = Icon {
    name: "ol-book-open",
    view: 16.0,
    body: r#"<path d="M2.5 3.8C4.8 3.2 6.8 3.6 8 4.7C9.2 3.6 11.2 3.2 13.5 3.8V12.2C11.2 11.6 9.2 12 8 13C6.8 12 4.8 11.6 2.5 12.2V3.8Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" fill="none"/><path d="M8 4.7V13" stroke="currentColor" stroke-width="1.5"/>"#,
};

pub static PLUS: Icon = Icon {
    name: "ol-plus",
    view: 16.0,
    body: r#"<path d="M8 3.2V12.8M3.2 8H12.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static SHIELD: Icon = Icon {
    name: "ol-shield",
    view: 16.0,
    body: r#"<path d="M8 2.2L13 4.2V7.8C13 10.9 10.9 13 8 14C5.1 13 3 10.9 3 7.8V4.2L8 2.2Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" fill="none"/>"#,
};

pub static USERS: Icon = Icon {
    name: "ol-users",
    view: 16.0,
    body: r#"<circle cx="6.2" cy="5.4" r="2.2" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M2.2 13C2.5 10.6 4.1 9.4 6.2 9.4C8.3 9.4 9.9 10.6 10.2 13" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/><circle cx="11.4" cy="6.2" r="1.6" stroke="currentColor" stroke-width="1.4" fill="none"/><path d="M11.6 9.8C12.9 10 13.8 11 14 12.6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" fill="none"/>"#,
};

pub static BEAKER: Icon = Icon {
    name: "ol-beaker",
    view: 16.0,
    body: r#"<path d="M5.6 2.5H10.4M6.6 2.5V6.2L3.3 12.1C2.9 12.8 3.4 13.6 4.2 13.6H11.8C12.6 13.6 13.1 12.8 12.7 12.1L9.4 6.2V2.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M4.8 10.2H11.2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static DOWNLOAD: Icon = Icon {
    name: "ol-download",
    view: 16.0,
    body: r#"<path d="M8 2.8V10.2M5.2 7.6L8 10.4L10.8 7.6M3 12.8H13" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static EDIT: Icon = Icon {
    name: "ol-edit",
    view: 16.0,
    body: r#"<path d="M10.8 2.8L13.2 5.2L5.6 12.8L2.8 13.2L3.2 10.4L10.8 2.8Z" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" fill="none"/>"#,
};

pub static QUEUE: Icon = Icon {
    name: "ol-queue",
    view: 16.0,
    body: r#"<path d="M2.6 4H13.4M2.6 7.5H10.4M2.6 11H8.2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/><path d="M10.8 9.2L13.8 11L10.8 12.8V9.2Z" fill="currentColor"/>"#,
};

pub static TYPE_AA: Icon = Icon {
    name: "ol-type-aa",
    view: 16.0,
    body: r#"<path d="M2.4 12.4L5.2 4.2L8 12.4M3.3 9.9H7.1M9.8 7.8C10.3 7.2 11 7 11.8 7C12.9 7 13.6 7.6 13.6 8.6V12.4M13.6 9.8H11.3C10.3 9.8 9.6 10.3 9.6 11.1C9.6 11.9 10.2 12.5 11.2 12.5C12.2 12.5 13 12 13.6 11.2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static NOTES: Icon = Icon {
    name: "ol-notes",
    view: 16.0,
    body: r#"<rect x="3" y="2.4" width="10" height="11.2" rx="1.6" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M5.4 5.8H10.6M5.4 8.4H10.6M5.4 11H8.4" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static FOCUS: Icon = Icon {
    name: "ol-focus",
    view: 16.0,
    body: r#"<path d="M2.8 6V3.6C2.8 3.1 3.1 2.8 3.6 2.8H6M10 2.8H12.4C12.9 2.8 13.2 3.1 13.2 3.6V6M13.2 10V12.4C13.2 12.9 12.9 13.2 12.4 13.2H10M6 13.2H3.6C3.1 13.2 2.8 12.9 2.8 12.4V10" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" fill="none"/>"#,
};

pub static CLOSE: Icon = Icon {
    name: "ol-close",
    view: 16.0,
    body: r#"<path d="M4 4L12 12M12 4L4 12" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static KEY: Icon = Icon {
    name: "ol-key",
    view: 16.0,
    body: r#"<circle cx="5.4" cy="8" r="2.8" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M8.2 8H13.6M11.6 8V10.2M13.4 8V9.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
};

pub static ARROW_UP: Icon = Icon {
    name: "ol-arrow-up",
    view: 16.0,
    body: r#"<path d="M8 12.6V3.6M4.6 6.8L8 3.4L11.4 6.8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};

pub static ARROW_DOWN: Icon = Icon {
    name: "ol-arrow-down",
    view: 16.0,
    body: r#"<path d="M8 3.4V12.4M4.6 9.2L8 12.6L11.4 9.2" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};
