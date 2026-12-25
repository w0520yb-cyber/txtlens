#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! TxtLens GUI 骨架入口：`txtlens-app [文件路径]`。
//! 无参数时显示空状态页。

mod app;
mod fonts;
mod highlight;
mod keybind;
mod markdown;
mod prefs;
mod source;
mod update;

use std::path::PathBuf;

use app::TxtLensApp;
use source::{CoreSource, EmptySource, TextSource};

fn main() -> eframe::Result<()> {
    let arg = std::env::args().nth(1).map(PathBuf::from);
    let (source, message): (Box<dyn TextSource>, String) = match arg {
        Some(path) => match CoreSource::open(&path) {
            Ok(src) => {
                let msg = format!("已打开 {}", path.display());
                (Box::new(src), msg)
            }
            Err(e) => (
                Box::new(EmptySource),
                format!("打开失败 {}：{e}", path.display()),
            ),
        },
        None => (Box::new(EmptySource), String::new()),
    };

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([960.0, 640.0])
            .with_title(source.title())
            // 窗口/任务栏/Alt-Tab 图标（exe 资源图标只管文件图标，
            // 标题栏图标必须经 viewport 设置）。
            .with_icon(
                eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png"))
                    .expect("内置图标 PNG 应可解码"),
            ),
        ..Default::default()
    };
    eframe::run_native(
        "TxtLens",
        options,
        Box::new(|cc| Ok(Box::new(TxtLensApp::new(cc, source, message)))),
    )
}
