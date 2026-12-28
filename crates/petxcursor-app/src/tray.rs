use muda::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use petxcursor_core::blacklist::AutoPauseReason;
use petxcursor_core::config::{CursorMode, Language, PointerStyle, ResolvedLanguage};
use petxcursor_pack::{list_all_pack_summaries, PackSummary};
use petxcursor_platform::detect_system_language_is_zh;
use std::path::Path;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};
use tray_icon::{Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// Typed actions emitted by clicking items in the system tray / menu bar dropdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    OpenSettings,
    SelectPointerStyle(PointerStyle),
    TogglePaused,
    ToggleSound,
    SelectPack(String),
    ExportTemplate,
    OpenLogsDir,
    Quit,
}

/// Snapshot of resident state reflected in the native tray menu and tooltip.
#[derive(Debug, Clone)]
pub struct TrayStateSnapshot<'a> {
    pub active_pack_id: &'a str,
    pub pointer_style: PointerStyle,
    pub cursor_mode: CursorMode,
    pub paused: bool,
    pub auto_paused_reason: Option<&'a AutoPauseReason>,
    pub sound_enabled: bool,
    pub hotkey_label: &'a str,
    pub language: Language,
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
    export_id: MenuId,
    open_logs_id: MenuId,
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
    export_id: MenuId,
    open_logs_id: MenuId,
    quit_id: MenuId,
}

impl TrayController {
    pub fn new(state: &TrayStateSnapshot<'_>, packs_dir: Option<&Path>) -> Result<Self, String> {
        let built = build_tray_menu(state, packs_dir)?;

        let (rgba, w, h) = build_cat_tray_icon_rgba();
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
            export_id: built.export_id,
            open_logs_id: built.open_logs_id,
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
        self.export_id = built.export_id;
        self.open_logs_id = built.open_logs_id;
        self.quit_id = built.quit_id;
        let tip = format_tooltip(state, self.lang, &self.pack_items);
        let _ = self.tray_icon.set_tooltip(Some(tip));
        Ok(())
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
            } else if event.id == self.quit_id {
                commands.push(TrayCommand::Quit);
            } else if let Some((pack_id, _, _)) = self
                .pack_items
                .iter()
                .find(|(_, _, item)| *item.id() == event.id)
            {
                commands.push(TrayCommand::SelectPack(pack_id.clone()));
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

    let export_item = MenuItem::new(
        lang.t("导出创作者模板...", "Export Creator Template..."),
        true,
        None,
    );
    let open_logs_item = MenuItem::new(lang.t("打开日志目录", "Open Logs Folder"), true, None);
    let quit_item = MenuItem::new(lang.t("退出 petxcursor", "Quit petxcursor"), true, None);

    let settings_id = settings_item.id().clone();
    let export_id = export_item.id().clone();
    let open_logs_id = open_logs_item.id().clone();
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
    for (_, _, item) in &pack_items {
        menu.append(item).map_err(|e| e.to_string())?;
    }
    menu.append(&PredefinedMenuItem::separator())
        .map_err(|e| e.to_string())?;
    menu.append(&export_item).map_err(|e| e.to_string())?;
    menu.append(&open_logs_item).map_err(|e| e.to_string())?;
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
        export_id,
        open_logs_id,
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

/// Renders a crisp 36×36 straight-RGBA cat-head icon for the menu bar / system tray.
/// On macOS (`with_icon_templated`), AppKit automatically adapts the black silhouette
/// to light and dark menu bar appearances while leaving eye cutouts transparent.
fn build_cat_tray_icon_rgba() -> (Vec<u8>, u32, u32) {
    let size = 36u32;
    let mut pm = Pixmap::new(size, size).expect("36x36 icon pixmap");

    let mut solid = Paint::default();
    solid.set_color(Color::from_rgba8(20, 20, 24, 255));
    solid.anti_alias = true;

    // Left pointed cat ear.
    let mut pb = PathBuilder::new();
    pb.move_to(6.0, 17.0);
    pb.line_to(7.5, 4.5);
    pb.line_to(16.5, 11.5);
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &solid, FillRule::Winding, Transform::identity(), None);
    }

    // Right pointed cat ear.
    let mut pb = PathBuilder::new();
    pb.move_to(30.0, 17.0);
    pb.line_to(28.5, 4.5);
    pb.line_to(19.5, 11.5);
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(&p, &solid, FillRule::Winding, Transform::identity(), None);
    }

    // Rounded cat head silhouette.
    if let Some(head_rect) = Rect::from_xywh(5.0, 10.5, 26.0, 21.5) {
        if let Some(head) = PathBuilder::from_oval(head_rect) {
            pm.fill_path(
                &head,
                &solid,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // Cut out expressive eyes and tiny nose using BlendMode::Clear so template tinting stays crisp.
    let mut cutout = Paint::default();
    cutout.set_color(Color::from_rgba8(0, 0, 0, 0));
    cutout.blend_mode = tiny_skia::BlendMode::Clear;
    cutout.anti_alias = true;

    for (ex, ey) in [(13.0_f32, 20.5_f32), (23.0_f32, 20.5_f32)] {
        if let Some(r) = Rect::from_xywh(ex - 2.3, ey - 2.7, 4.6, 5.4) {
            if let Some(eye) = PathBuilder::from_oval(r) {
                pm.fill_path(
                    &eye,
                    &cutout,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }

    // Tiny triangular cat nose cutout.
    let mut nose = PathBuilder::new();
    nose.move_to(16.2, 24.5);
    nose.line_to(19.8, 24.5);
    nose.line_to(18.0, 26.8);
    nose.close();
    if let Some(p) = nose.finish() {
        pm.fill_path(&p, &cutout, FillRule::Winding, Transform::identity(), None);
    }

    // Convert premultiplied RGBA8 from tiny-skia to straight RGBA8 for `tray_icon::Icon::from_rgba`.
    let mut straight = vec![0u8; pm.data().len()];
    for (s, d) in pm
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(straight.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = s[3];
        if a == 0 {
            d.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            d.copy_from_slice(s);
        } else {
            let af = a as f32 / 255.0;
            d[0] = ((s[0] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            d[1] = ((s[1] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            d[2] = ((s[2] as f32 / af).round()).clamp(0.0, 255.0) as u8;
            d[3] = a;
        }
    }

    (straight, size, size)
}
