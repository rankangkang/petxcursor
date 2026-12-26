use muda::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use petcursor_core::config::CursorMode;
use petcursor_pack::{builtin_summaries, scan_pack_summary, PackSummary};
use std::fs;
use std::path::Path;
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// Typed actions emitted by clicking items in the system tray / menu bar dropdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    ToggleCursorMode,
    TogglePaused,
    SelectPack(String),
    ExportTemplate,
    OpenLogsDir,
    Quit,
}

/// Manages the native macOS menu bar / Windows system tray icon and its `muda` menu.
pub struct TrayController {
    tray_icon: TrayIcon,
    _menu: Menu,
    header_item: MenuItem,
    replace_mode_item: CheckMenuItem,
    toggle_item: CheckMenuItem,
    pack_items: Vec<(String, String, CheckMenuItem)>,
    export_id: MenuId,
    open_logs_id: MenuId,
    quit_id: MenuId,
}

impl TrayController {
    pub fn new(
        active_pack_id: &str,
        cursor_mode: CursorMode,
        paused: bool,
        hotkey_label: &str,
        packs_dir: Option<&Path>,
    ) -> Result<Self, String> {
        let packs = collect_available_packs(packs_dir);
        let menu = Menu::new();

        let header_item = MenuItem::new(format_header(cursor_mode), false, None);
        let replace_mode_item = CheckMenuItem::new(
            "隐藏系统光标替换模式 / Replace System Cursor",
            true,
            cursor_mode == CursorMode::Replace,
            None,
        );
        let toggle_label = format!("显示宠物 / Show Pet ({hotkey_label})");
        let toggle_item = CheckMenuItem::new(toggle_label, true, !paused, None);

        let pets_header = MenuItem::new("切换宠物 / Switch Pet", false, None);
        let mut pack_items = Vec::new();
        for summary in &packs {
            let display_name = format_pack_label(summary);
            let checked = summary.meta.id == active_pack_id;
            let item = CheckMenuItem::new(&display_name, true, checked, None);
            pack_items.push((summary.meta.id.clone(), display_name, item));
        }

        let export_item = MenuItem::new("导出示例宠物包 / Export Template...", true, None);
        let open_logs_item = MenuItem::new("打开日志目录 / Open Logs", true, None);
        let quit_item = MenuItem::new("退出 PetCursor / Quit", true, None);

        let export_id = export_item.id().clone();
        let open_logs_id = open_logs_item.id().clone();
        let quit_id = quit_item.id().clone();

        menu.append(&header_item).map_err(|e| e.to_string())?;
        menu.append(&replace_mode_item)
            .map_err(|e| e.to_string())?;
        menu.append(&toggle_item).map_err(|e| e.to_string())?;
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

        let (rgba, w, h) = build_cat_tray_icon_rgba();
        let icon = Icon::from_rgba(rgba, w, h)
            .map_err(|e| format!("failed to build tray icon image: {e}"))?;

        let mut builder = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_tooltip(format_tooltip(
                active_pack_id,
                cursor_mode,
                paused,
                &pack_items,
            ));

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
            _menu: menu,
            header_item,
            replace_mode_item,
            toggle_item,
            pack_items,
            export_id,
            open_logs_id,
            quit_id,
        })
    }

    /// Drains pending `muda` menu events into typed commands.
    pub fn poll_commands(&self) -> Vec<TrayCommand> {
        let mut commands = Vec::new();
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == *self.replace_mode_item.id() {
                commands.push(TrayCommand::ToggleCursorMode);
            } else if event.id == *self.toggle_item.id() {
                commands.push(TrayCommand::TogglePaused);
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
            }
        }
        commands
    }

    /// Synchronizes header, checkmarks, and tooltip with the live resident state.
    pub fn sync_state(&self, active_pack_id: &str, cursor_mode: CursorMode, paused: bool) {
        self.header_item.set_text(format_header(cursor_mode));
        self.replace_mode_item
            .set_checked(cursor_mode == CursorMode::Replace);
        self.toggle_item.set_checked(!paused);
        for (id, _, item) in &self.pack_items {
            item.set_checked(id == active_pack_id);
        }
        let tip = format_tooltip(active_pack_id, cursor_mode, paused, &self.pack_items);
        let _ = self.tray_icon.set_tooltip(Some(tip));
    }
}

fn format_header(mode: CursorMode) -> &'static str {
    match mode {
        CursorMode::Companion => "PetCursor · 伴随模式 (Companion)",
        CursorMode::Replace => "PetCursor · 替换模式 (Replace Cursor)",
    }
}

fn collect_available_packs(packs_dir: Option<&Path>) -> Vec<PackSummary> {
    let mut list = builtin_summaries();
    let Some(dir) = packs_dir else {
        return list;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return list;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && path.join("pack.toml").is_file() {
            if let Ok(summary) = scan_pack_summary(&path) {
                if !list.iter().any(|existing| existing.meta.id == summary.meta.id) {
                    list.push(summary);
                }
            }
        }
    }
    list
}

fn format_pack_label(summary: &PackSummary) -> String {
    match &summary.meta.name_zh {
        Some(zh) if !zh.trim().is_empty() => format!("{zh} ({})", summary.meta.name),
        _ => summary.meta.name.clone(),
    }
}

fn format_tooltip(
    active_pack_id: &str,
    cursor_mode: CursorMode,
    paused: bool,
    pack_items: &[(String, String, CheckMenuItem)],
) -> String {
    let name = pack_items
        .iter()
        .find(|(id, _, _)| id == active_pack_id)
        .map(|(_, label, _)| label.as_str())
        .unwrap_or(active_pack_id);
    if paused {
        format!("PetCursor — {name} (已暂停)")
    } else {
        match cursor_mode {
            CursorMode::Companion => format!("PetCursor — {name} (伴随模式)"),
            CursorMode::Replace => format!("PetCursor — {name} (替换模式)"),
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
