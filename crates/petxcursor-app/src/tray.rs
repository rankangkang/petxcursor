use muda::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use petxcursor_core::blacklist::AutoPauseReason;
use petxcursor_core::config::{CursorMode, Language, PointerStyle, ResolvedLanguage};
use petxcursor_pack::{is_builtin_v2_pack_id, list_all_pack_summaries, PackSummary};
use petxcursor_platform::detect_system_language_is_zh;
use petxcursor_render::{pixmap_to_straight_rgba, render_paw_mark_pixmap};
use std::path::Path;
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// Typed actions emitted by clicking items in the system tray / menu bar dropdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    OpenSettings,
    SelectPointerStyle(PointerStyle),
    TogglePaused,
    ToggleSound,
    SelectPack(String),
    SelectAppIcon(Option<String>),
    ExportTemplate,
    OpenLogsDir,
    CheckUpdates,
    DownloadUpdate,
    OpenDownloadedUpdate,
    Quit,
}

/// Snapshot of resident state reflected in the native tray menu and tooltip.
#[derive(Debug, Clone)]
pub struct TrayStateSnapshot<'a> {
    pub active_pack_id: &'a str,
    pub app_icon_pack_id: Option<&'a str>,
    pub pointer_style: PointerStyle,
    pub cursor_mode: CursorMode,
    pub paused: bool,
    pub auto_paused_reason: Option<&'a AutoPauseReason>,
    pub sound_enabled: bool,
    pub hotkey_label: &'a str,
    pub language: Language,
    pub update_available_version: Option<&'a str>,
    pub update_busy: bool,
    pub update_downloaded: bool,
}

/// Manages the native macOS menu bar / Windows system tray icon and its `muda` menu.
pub struct TrayController {
    tray_icon: TrayIcon,
    _menu: Menu,
    lang: ResolvedLanguage,
    header_item: MenuItem,
    settings_id: MenuId,
    _style_submenu: Submenu,
    style_items: Vec<(PointerStyle, CheckMenuItem)>,
    toggle_item: CheckMenuItem,
    sound_item: CheckMenuItem,
    pack_items: Vec<(String, String, CheckMenuItem)>,
    _app_icon_submenu: Submenu,
    app_icon_follow_item: CheckMenuItem,
    app_icon_items: Vec<(String, CheckMenuItem)>,
    export_id: MenuId,
    open_logs_id: MenuId,
    check_updates_id: MenuId,
    download_update_id: Option<MenuId>,
    open_downloaded_id: Option<MenuId>,
    quit_id: MenuId,
}

struct BuiltTrayMenu {
    menu: Menu,
    lang: ResolvedLanguage,
    header_item: MenuItem,
    settings_id: MenuId,
    style_submenu: Submenu,
    style_items: Vec<(PointerStyle, CheckMenuItem)>,
    toggle_item: CheckMenuItem,
    sound_item: CheckMenuItem,
    pack_items: Vec<(String, String, CheckMenuItem)>,
    app_icon_submenu: Submenu,
    app_icon_follow_item: CheckMenuItem,
    app_icon_items: Vec<(String, CheckMenuItem)>,
    export_id: MenuId,
    open_logs_id: MenuId,
    check_updates_id: MenuId,
    download_update_id: Option<MenuId>,
    open_downloaded_id: Option<MenuId>,
    quit_id: MenuId,
}

impl TrayController {
    pub fn new(state: &TrayStateSnapshot<'_>, packs_dir: Option<&Path>) -> Result<Self, String> {
        let built = build_tray_menu(state, packs_dir)?;

        let (rgba, w, h) = build_paw_tray_icon_rgba();
        let icon = Icon::from_rgba(rgba, w, h)
            .map_err(|e| format!("failed to build tray icon image: {e}"))?;

        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(built.menu.clone()))
            .with_tooltip(format_tooltip(state, built.lang, &built.pack_items));

        #[cfg(target_os = "macos")]
        {
            builder = builder.with_icon_templated(icon);
        }
        #[cfg(not(target_os = "macos"))]
        {
            builder = builder.with_icon(icon);
        }

        let tray_icon = builder
            .build()
            .map_err(|e| format!("failed to create native tray icon: {e}"))?;

        Ok(Self {
            tray_icon,
            _menu: built.menu,
            lang: built.lang,
            header_item: built.header_item,
            settings_id: built.settings_id,
            _style_submenu: built.style_submenu,
            style_items: built.style_items,
            toggle_item: built.toggle_item,
            sound_item: built.sound_item,
            pack_items: built.pack_items,
            _app_icon_submenu: built.app_icon_submenu,
            app_icon_follow_item: built.app_icon_follow_item,
            app_icon_items: built.app_icon_items,
            export_id: built.export_id,
            open_logs_id: built.open_logs_id,
            check_updates_id: built.check_updates_id,
            download_update_id: built.download_update_id,
            open_downloaded_id: built.open_downloaded_id,
            quit_id: built.quit_id,
        })
    }

    /// Rebuilds the native tray dropdown menu (e.g. after importing a custom pack, changing hotkey, or switching language).
    pub fn refresh_menu(
        &mut self,
        state: &TrayStateSnapshot<'_>,
        packs_dir: Option<&Path>,
    ) -> Result<(), String> {
        let built = build_tray_menu(state, packs_dir)?;
        self.tray_icon.set_menu(Some(Box::new(built.menu.clone())));
        self._menu = built.menu;
        self.lang = built.lang;
        self.header_item = built.header_item;
        self.settings_id = built.settings_id;
        self._style_submenu = built.style_submenu;
        self.style_items = built.style_items;
        self.toggle_item = built.toggle_item;
        self.sound_item = built.sound_item;
        self.pack_items = built.pack_items;
        self._app_icon_submenu = built.app_icon_submenu;
        self.app_icon_follow_item = built.app_icon_follow_item;
        self.app_icon_items = built.app_icon_items;
        self.export_id = built.export_id;
        self.open_logs_id = built.open_logs_id;
        self.check_updates_id = built.check_updates_id;
        self.download_update_id = built.download_update_id;
        self.open_downloaded_id = built.open_downloaded_id;
        self.quit_id = built.quit_id;
        let tip = format_tooltip(state, self.lang, &self.pack_items);
        let _ = self.tray_icon.set_tooltip(Some(tip));
        Ok(())
    }

    /// Replaces the native tray icon with a full-color straight-RGBA image (used on Windows).
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn set_custom_icon_rgba(&self, rgba: Vec<u8>, w: u32, h: u32) -> Result<(), String> {
        let icon = Icon::from_rgba(rgba, w, h)
            .map_err(|e| format!("failed to build tray icon image: {e}"))?;
        self.tray_icon
            .set_icon(Some(icon))
            .map_err(|e| format!("failed to update tray icon: {e}"))
    }

    /// Drains pending `muda` menu events and tray icon double-clicks into typed commands.
    pub fn poll_commands(&self) -> Vec<TrayCommand> {
        let mut commands = Vec::new();
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if matches!(
                event,
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                commands.push(TrayCommand::OpenSettings);
            }
        }
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.settings_id {
                commands.push(TrayCommand::OpenSettings);
            } else if event.id == *self.toggle_item.id() {
                commands.push(TrayCommand::TogglePaused);
            } else if event.id == *self.sound_item.id() {
                commands.push(TrayCommand::ToggleSound);
            } else if event.id == self.export_id {
                commands.push(TrayCommand::ExportTemplate);
            } else if event.id == self.open_logs_id {
                commands.push(TrayCommand::OpenLogsDir);
            } else if event.id == self.check_updates_id {
                commands.push(TrayCommand::CheckUpdates);
            } else if self.download_update_id.as_ref() == Some(&event.id) {
                commands.push(TrayCommand::DownloadUpdate);
            } else if self.open_downloaded_id.as_ref() == Some(&event.id) {
                commands.push(TrayCommand::OpenDownloadedUpdate);
            } else if event.id == self.quit_id {
                commands.push(TrayCommand::Quit);
            } else if event.id == *self.app_icon_follow_item.id() {
                commands.push(TrayCommand::SelectAppIcon(None));
            } else if let Some((pack_id, _, _)) = self
                .pack_items
                .iter()
                .find(|(_, _, item)| *item.id() == event.id)
            {
                commands.push(TrayCommand::SelectPack(pack_id.clone()));
            } else if let Some((pack_id, _)) = self
                .app_icon_items
                .iter()
                .find(|(_, item)| *item.id() == event.id)
            {
                commands.push(TrayCommand::SelectAppIcon(Some(pack_id.clone())));
            } else if let Some((style, _)) = self
                .style_items
                .iter()
                .find(|(_, item)| *item.id() == event.id)
            {
                commands.push(TrayCommand::SelectPointerStyle(*style));
            }
        }
        commands
    }

    /// Synchronizes header, checkmarks, and tooltip with the live resident state.
    pub fn sync_state(&self, state: &TrayStateSnapshot<'_>) {
        self.header_item.set_text(format_header(
            state.cursor_mode,
            state.paused,
            state.auto_paused_reason,
            self.lang,
        ));
        for (style, item) in &self.style_items {
            item.set_checked(*style == state.pointer_style);
        }
        self.toggle_item.set_checked(!state.paused);
        self.sound_item.set_checked(state.sound_enabled);
        for (id, _, item) in &self.pack_items {
            item.set_checked(id == state.active_pack_id);
        }
        self.app_icon_follow_item
            .set_checked(state.app_icon_pack_id.is_none());
        for (id, item) in &self.app_icon_items {
            item.set_checked(state.app_icon_pack_id == Some(id.as_str()));
        }
        let tip = format_tooltip(state, self.lang, &self.pack_items);
        let _ = self.tray_icon.set_tooltip(Some(tip));
    }
}

fn resolve_lang(pref: Language) -> ResolvedLanguage {
    pref.resolve_with_system(detect_system_language_is_zh())
}

fn build_tray_menu(
    state: &TrayStateSnapshot<'_>,
    packs_dir: Option<&Path>,
) -> Result<BuiltTrayMenu, String> {
    let lang = resolve_lang(state.language);
    let packs = list_all_pack_summaries(packs_dir);
    let menu = Menu::new();

    let header_item = MenuItem::new(
        format_header(
            state.cursor_mode,
            state.paused,
            state.auto_paused_reason,
            lang,
        ),
        false,
        None,
    );
    let settings_item = MenuItem::new(lang.t("设置与预览...", "Settings & Preview..."), true, None);
    let style_submenu = Submenu::new(lang.t("指针样式", "Pointer Style"), true);
    let mut style_items = Vec::with_capacity(PointerStyle::ALL.len());
    for style in PointerStyle::ALL {
        let item = CheckMenuItem::new(
            format_pointer_style_label(style, lang),
            true,
            state.pointer_style == style,
            None,
        );
        style_submenu.append(&item).map_err(|e| e.to_string())?;
        style_items.push((style, item));
    }
    let toggle_label = if lang.is_zh() {
        format!("显示宠物 ({})", state.hotkey_label)
    } else {
        format!("Show Pet ({})", state.hotkey_label)
    };
    let toggle_item = CheckMenuItem::new(toggle_label, true, !state.paused, None);
    let sound_item = CheckMenuItem::new(
        lang.t("启用交互音效", "Interaction Sounds"),
        true,
        state.sound_enabled,
        None,
    );

    let pets_header = MenuItem::new(lang.t("切换宠物", "Switch Pet"), false, None);
    let mut pack_items = Vec::new();
    for summary in &packs {
        let display_name = format_pack_label(summary, lang);
        let checked = summary.meta.id == state.active_pack_id;
        let item = CheckMenuItem::new(&display_name, true, checked, None);
        pack_items.push((summary.meta.id.clone(), display_name, item));
    }

    let app_icon_submenu = Submenu::new(lang.t("应用图标", "App Icon"), true);
    let app_icon_follow_item = CheckMenuItem::new(
        lang.t("跟随当前宠物", "Follow active pet"),
        true,
        state.app_icon_pack_id.is_none(),
        None,
    );
    app_icon_submenu
        .append(&app_icon_follow_item)
        .map_err(|e| e.to_string())?;
    app_icon_submenu
        .append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    let mut app_icon_items = Vec::with_capacity(packs.len());
    for summary in &packs {
        let display_name = format_pack_label(summary, lang);
        let checked = state.app_icon_pack_id == Some(summary.meta.id.as_str());
        let item = CheckMenuItem::new(&display_name, true, checked, None);
        app_icon_submenu.append(&item).map_err(|e| e.to_string())?;
        app_icon_items.push((summary.meta.id.clone(), item));
    }

    let export_item = MenuItem::new(
        lang.t("导出创作者模板...", "Export Creator Template..."),
        true,
        None,
    );
    let open_logs_item = MenuItem::new(lang.t("打开日志目录", "Open Logs Folder"), true, None);
    let check_updates_label = if state.update_busy {
        lang.t("正在检查更新...", "Checking for Updates...")
    } else {
        lang.t("检查更新...", "Check for Updates...")
    };
    let check_updates_item = MenuItem::new(check_updates_label, !state.update_busy, None);
    let download_update_item = state.update_available_version.map(|version| {
        let label = if lang.is_zh() {
            format!("下载更新 v{version}...")
        } else {
            format!("Download Update v{version}...")
        };
        MenuItem::new(label, !state.update_busy, None)
    });
    let open_downloaded_item = if state.update_downloaded {
        Some(MenuItem::new(
            lang.t("打开已下载的更新", "Open Downloaded Update"),
            true,
            None,
        ))
    } else {
        None
    };
    let quit_item = MenuItem::new(lang.t("退出 petxcursor", "Quit petxcursor"), true, None);

    let settings_id = settings_item.id().clone();
    let export_id = export_item.id().clone();
    let open_logs_id = open_logs_item.id().clone();
    let check_updates_id = check_updates_item.id().clone();
    let download_update_id = download_update_item.as_ref().map(|item| item.id().clone());
    let open_downloaded_id = open_downloaded_item.as_ref().map(|item| item.id().clone());
    let quit_id = quit_item.id().clone();

    menu.append(&header_item).map_err(|e| e.to_string())?;
    menu.append(&settings_item).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&style_submenu).map_err(|e| e.to_string())?;
    menu.append(&toggle_item).map_err(|e| e.to_string())?;
    menu.append(&sound_item).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&pets_header).map_err(|e| e.to_string())?;
    let mut prev_group = 0u8;
    for (id, _, item) in &pack_items {
        let group = if is_builtin_v2_pack_id(id) {
            1
        } else if packs.iter().any(|p| p.meta.id == *id && p.builtin) {
            0
        } else {
            2
        };
        if !pack_items.is_empty() && group != prev_group {
            menu.append(&PredefinedMenuItem::separator())
                .map_err(|e| e.to_string())?;
        }
        prev_group = group;
        menu.append(item).map_err(|e| e.to_string())?;
    }
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&app_icon_submenu).map_err(|e| e.to_string())?;
    menu.append(&export_item).map_err(|e| e.to_string())?;
    menu.append(&open_logs_item).map_err(|e| e.to_string())?;
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&check_updates_item)
        .map_err(|e| e.to_string())?;
    if let Some(item) = &download_update_item {
        menu.append(item).map_err(|e| e.to_string())?;
    }
    if let Some(item) = &open_downloaded_item {
        menu.append(item).map_err(|e| e.to_string())?;
    }
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&quit_item).map_err(|e| e.to_string())?;

    Ok(BuiltTrayMenu {
        menu,
        lang,
        header_item,
        settings_id,
        style_submenu,
        style_items,
        toggle_item,
        sound_item,
        pack_items,
        app_icon_submenu,
        app_icon_follow_item,
        app_icon_items,
        export_id,
        open_logs_id,
        check_updates_id,
        download_update_id,
        open_downloaded_id,
        quit_id,
    })
}

fn format_pointer_style_label(style: PointerStyle, lang: ResolvedLanguage) -> &'static str {
    match style {
        PointerStyle::System => lang.t("系统光标", "System"),
        PointerStyle::SoftDot => lang.t("柔和圆点", "Soft dot"),
        PointerStyle::LaserDot => lang.t("激光点", "Laser"),
        PointerStyle::YarnBall => lang.t("毛线球", "Yarn ball"),
        PointerStyle::Bone => lang.t("小骨头", "Bone"),
    }
}

fn format_header(
    mode: CursorMode,
    paused: bool,
    auto_paused: Option<&AutoPauseReason>,
    lang: ResolvedLanguage,
) -> String {
    if paused {
        return lang
            .t("petxcursor · 已暂停", "petxcursor · Paused")
            .to_string();
    }
    if let Some(reason) = auto_paused {
        let detail = reason.format_localized(lang.is_zh());
        return if lang.is_zh() {
            format!("petxcursor · 自动暂停（{detail}）")
        } else {
            format!("petxcursor · Auto-Paused ({detail})")
        };
    }
    match mode {
        CursorMode::Companion => lang
            .t("petxcursor · 伴随模式", "petxcursor · Companion Mode")
            .to_string(),
        CursorMode::Replace => lang
            .t("petxcursor · 替换模式", "petxcursor · Replace Cursor")
            .to_string(),
    }
}

fn format_pack_label(summary: &PackSummary, lang: ResolvedLanguage) -> String {
    if lang.is_zh() {
        if let Some(zh) = &summary.meta.name_zh {
            if !zh.trim().is_empty() {
                return format!("{zh} ({})", summary.meta.name);
            }
        }
    }
    summary.meta.name.clone()
}

fn format_tooltip(
    state: &TrayStateSnapshot<'_>,
    lang: ResolvedLanguage,
    pack_items: &[(String, String, CheckMenuItem)],
) -> String {
    let name = pack_items
        .iter()
        .find(|(id, _, _)| id == state.active_pack_id)
        .map(|(_, label, _)| label.as_str())
        .unwrap_or(state.active_pack_id);
    if state.paused {
        return if lang.is_zh() {
            format!("petxcursor — {name}（已暂停）")
        } else {
            format!("petxcursor — {name} (Paused)")
        };
    }
    if let Some(reason) = state.auto_paused_reason {
        let detail = reason.format_localized(lang.is_zh());
        return if lang.is_zh() {
            format!("petxcursor — {name}（自动暂停：{detail}）")
        } else {
            format!("petxcursor — {name} (Auto-Paused: {detail})")
        };
    }
    match state.cursor_mode {
        CursorMode::Companion => {
            if lang.is_zh() {
                format!("petxcursor — {name}（伴随模式）")
            } else {
                format!("petxcursor — {name} (Companion)")
            }
        }
        CursorMode::Replace => {
            if lang.is_zh() {
                format!("petxcursor — {name}（替换模式）")
            } else {
                format!("petxcursor — {name} (Replace Cursor)")
            }
        }
    }
}

/// Renders a crisp 36×36 straight-RGBA paw-print icon for the menu bar / system tray.
/// On macOS (`with_icon_templated`), AppKit automatically adapts the silhouette
/// to light and dark menu bar appearances.
fn build_paw_tray_icon_rgba() -> (Vec<u8>, u32, u32) {
    let size = 36u32;
    let pm = render_paw_mark_pixmap(size, [20, 20, 24, 255]).expect("36x36 paw icon pixmap");
    (pixmap_to_straight_rgba(&pm), size, size)
}
