fn main() {
    println!("cargo:rerun-if-changed=../../vera.ico");
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "desktop_init",
            "desktop_window",
            "desktop_chat",
            "desktop_files",
            "read_workspace_file",
            "read_legacy_import",
            "finish_legacy_import",
            "terminal_start",
            "terminal_control",
            "browser_command",
            "agent_session",
            "agent_profile",
            "agent_skill",
            "agent_upload",
            "agent_task",
            "agent_watch",
            "agent_unwatch",
        ]),
    ))
    .expect("could not generate Vera desktop resources");
}
