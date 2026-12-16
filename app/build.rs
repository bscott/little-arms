use cxx_qt_build::{CppFile, CxxQtBuilder, MocArguments, QmlFile, QmlModule};

const QML: &[&str] = &[
    "qml/Main.qml",
    "qml/Sidebar.qml",
    "qml/TopBar.qml",
    "qml/SessionPicker.qml",
    "qml/PaneArea.qml",
    "qml/PaneCard.qml",
    "qml/FileDrop.qml",
    "qml/CommandPalette.qml",
    "qml/ContextMenu.qml",
    "qml/LeaderHint.qml",
    "qml/FadeText.qml",
    "qml/LinkNotice.qml",
    "qml/PasteConfirm.qml",
    "qml/Icon.qml",
    "qml/IconButton.qml",
    "qml/ProgramIcon.qml",
    "qml/StatusDot.qml",
    "qml/ActivityList.qml",
    "qml/ActivityPopover.qml",
    // Settings: the overlay, its controls and the custom pages. Generic
    // pages come from SettingsSchema.js; ServerPage.qml and
    // RemoteHostsPage.qml slot in by name when they exist.
    "qml/settings/SettingsWindow.qml",
    "qml/settings/SettingsPage.qml",
    "qml/settings/SettingRow.qml",
    "qml/settings/SettingGroup.qml",
    "qml/settings/SettingSwitch.qml",
    "qml/settings/SettingSegmented.qml",
    "qml/settings/SettingMenu.qml",
    "qml/settings/SettingSlider.qml",
    "qml/settings/SettingButton.qml",
    "qml/settings/IntegrationsPage.qml",
    "qml/settings/ShortcutsPage.qml",
    "qml/settings/ThemesPage.qml",
    "qml/settings/TerminalPage.qml",
    "qml/settings/NotificationsPage.qml",
    "qml/HostSheet.qml",
    "qml/SshPrompt.qml",
    "qml/settings/ServerPage.qml",
    "qml/settings/Devices.qml",
    "qml/settings/QrCode.qml",
    "qml/settings/RemoteHostsPage.qml",
];

// Shared design tokens and settings, as QML singletons.
const SINGLETONS: &[&str] = &["qml/Style.qml", "qml/Prefs.qml", "qml/Remote.qml", "qml/Nav.qml"];

// Plain JS libraries ride along as resources at the module's path.
const JS: &[&str] = &["qml/Actions.js", "qml/Icons.js", "qml/Programs.js", "qml/Glyphs.js", "qml/Activity.js", "qml/SettingsSchema.js"];

fn main() {
    // libghostty-vt, Ghostty's terminal library, built from its own source
    // release by scripts/build-libghostty-vt.sh into third_party/ and linked
    // in statically, so the app needs no Ghostty install. LIBGHOSTTY_VT_DIR
    // names another prefix (relative ones from the workspace root).
    println!("cargo::rerun-if-env-changed=LIBGHOSTTY_VT_DIR");
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let vt_dir = match std::env::var_os("LIBGHOSTTY_VT_DIR") {
        Some(dir) => workspace.join(std::path::PathBuf::from(dir)),
        None => workspace.join("third_party/libghostty-vt"),
    };
    let vt_dir = vt_dir.canonicalize().unwrap_or(vt_dir);
    assert!(
        vt_dir.join("include/ghostty/vt.h").is_file(),
        "no libghostty-vt in {}: run scripts/build-libghostty-vt.sh, or set LIBGHOSTTY_VT_DIR",
        vt_dir.display()
    );
    let vt_lib = vt_dir.join("lib");
    println!("cargo::rerun-if-changed={}", vt_lib.join("libghostty-vt.a").display());
    println!("cargo::rustc-link-search=native={}", vt_lib.display());
    // xkbcommon and wayland-client, for reading the compositor's keymap
    // (cpp/xkb_keymap.cpp). Both come with qt6-wayland.
    let mut system_includes = Vec::new();
    for lib in ["xkbcommon", "wayland-client"] {
        let flags = |arg: &str| {
            let out = std::process::Command::new("pkg-config")
                .args([arg, lib])
                .output()
                .unwrap_or_else(|e| panic!("can't run pkg-config for {lib}: {e}"));
            assert!(out.status.success(), "pkg-config can't find {lib}: install it (libxkbcommon, wayland)");
            String::from_utf8_lossy(&out.stdout).split_whitespace().map(str::to_owned).collect::<Vec<_>>()
        };
        for flag in flags("--libs") {
            if let Some(dir) = flag.strip_prefix("-L") {
                println!("cargo::rustc-link-search=native={dir}");
            } else if let Some(name) = flag.strip_prefix("-l") {
                println!("cargo::rustc-link-lib={name}");
            }
        }
        system_includes.extend(flags("--cflags-only-I").into_iter().filter_map(|f| f.strip_prefix("-I").map(str::to_owned)));
    }
    println!("cargo::rerun-if-env-changed=PKG_CONFIG_PATH");
    for f in QML.iter().chain(SINGLETONS).chain(JS) {
        println!("cargo::rerun-if-changed={f}");
    }
    println!("cargo::rerun-if-changed=../packaging/icons/little-arms.svg");
    println!("cargo::rerun-if-changed=../packaging/icons/little-arms-mark.svg");
    // Rex's program glyphs that keep their own colors (scripts/import-rex-glyphs.py).
    println!("cargo::rerun-if-changed=resources/glyphs");
    let mut glyphs: Vec<String> = std::fs::read_dir("resources/glyphs")
        .map(|dir| dir.filter_map(|e| e.ok()).map(|e| format!("resources/glyphs/{}", e.file_name().to_string_lossy())).collect())
        .unwrap_or_default();
    glyphs.retain(|f| f.ends_with(".svg"));
    glyphs.sort();
    let module = QmlModule::new("LittleArms")
        .qml_files(QML.iter().copied())
        .qml_files(SINGLETONS.iter().map(|f| QmlFile::from(*f).singleton(true)));
    let builder = CxxQtBuilder::new_qml_module(module)
        .qt_module("Quick")
        .qt_module("DBus")
        .qrc("resources/brand.qrc")
        .qrc_resources(JS.iter().copied())
        .qrc_resources(glyphs.iter().map(String::as_str))
        .files(["src/integrations.rs", "src/platform.rs", "src/terminal_ffi.rs", "src/theme.rs", "src/workspace.rs"])
        .cpp_files(["cpp/desktop.cpp", "cpp/clipboard_image.cpp", "cpp/kitty_images.cpp", "cpp/link_detect.cpp", "cpp/notifier.cpp", "cpp/platform.cpp", "cpp/terminal_core.cpp", "cpp/terminal_item.cpp", "cpp/xkb_keymap.cpp"])
        .cpp_file(CppFile::from("cpp/clipboard_image.h").moc_arguments(MocArguments::default().uri("LittleArms")))
        .cpp_file(CppFile::from("cpp/desktop.h").moc_arguments(MocArguments::default().uri("LittleArms")))
        .cpp_file(CppFile::from("cpp/notifier.h").moc_arguments(MocArguments::default().uri("LittleArms")))
        .cpp_file(CppFile::from("cpp/terminal_item.h").moc_arguments(MocArguments::default().uri("LittleArms")))
        .include_dir("cpp");
    // GHOSTTY_STATIC only changes symbol visibility on Windows; Linux
    // headers work the same for the static library.
    let builder = system_includes.iter().fold(builder, |b, dir| b.include_dir(dir));
    builder.include_dir(vt_dir.join("include")).build();
    // After build(): a linker that reads archives in order needs this after the C++ that calls it.
    if vt_lib.join("libghostty-vt.a").is_file() {
        println!("cargo::rustc-link-lib=static=ghostty-vt");
    } else {
        // A shared-only prefix: find it at run time too.
        println!("cargo::rustc-link-arg=-Wl,-rpath,{}", vt_lib.display());
        println!("cargo::rustc-link-lib=ghostty-vt");
    }
}
