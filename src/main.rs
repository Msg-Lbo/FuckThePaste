#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

mod app;
mod clipboard;
mod db;
mod models;
mod updater;

use std::process;

use windows_sys::Win32::{Foundation::CloseHandle, System::LibraryLoader::GetModuleHandleW};

fn main() {
    if let Some(code) = updater::apply_update_if_requested() {
        process::exit(code);
    }

    let background = std::env::args().any(|arg| arg == "--background");
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };

    let instance_guard = match app::acquire_single_instance() {
        Ok(Some(handle)) => handle,
        Ok(None) => {
            app::bring_existing_to_front();
            process::exit(0);
        }
        Err(error) => {
            app::show_error(
                std::ptr::null_mut(),
                "PasteFlow 无法启动",
                &error.to_string(),
            );
            process::exit(1);
        }
    };

    updater::cleanup_old_updates();
    let data_dir = db::default_data_dir();
    let database = match db::Database::open(&data_dir.join("history.db")) {
        Ok(database) => database,
        Err(error) => {
            app::show_error(
                std::ptr::null_mut(),
                "PasteFlow 无法读取历史",
                &format!("{}\n\n数据目录：{}", error, data_dir.display()),
            );
            process::exit(1);
        }
    };

    if let Err(error) = app::register_window_class(instance) {
        app::show_error(
            std::ptr::null_mut(),
            "PasteFlow 无法启动",
            &error.to_string(),
        );
        process::exit(1);
    }

    let application = Box::into_raw(Box::new(app::App::new(database)));
    let window = match app::create_main_window(instance, application, !background) {
        Ok(window) => window,
        Err(error) => {
            unsafe {
                drop(Box::from_raw(application));
            }
            app::show_error(
                std::ptr::null_mut(),
                "PasteFlow 无法启动",
                &error.to_string(),
            );
            process::exit(1);
        }
    };

    let code = app::run_message_loop(window);
    unsafe {
        if !instance_guard.is_null() {
            CloseHandle(instance_guard);
        }
    }
    process::exit(code);
}
