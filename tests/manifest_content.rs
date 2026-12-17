#![cfg(feature = "install")]

mod common;

use native_messaging::{install, manifest_path, remove, Scope};
use serde_json::{json, Value};
use serial_test::serial;
use std::path::Path;

#[test]
#[serial]
fn installed_manifests_have_browser_specific_allowlists() {
    let (_temp, _env) = common::sandbox_env();
    let name = "com.example.manifestcontent";
    let executable = if cfg!(windows) {
        Path::new(r"C:\Windows\System32\cmd.exe")
    } else {
        Path::new("/usr/bin/true")
    };
    let browsers = ["chrome", "firefox"];

    install(
        name,
        "A simulated host",
        executable,
        &["chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/".into()],
        &["native-test@example.com".into()],
        &browsers,
        Scope::User,
    )
    .unwrap();

    for (browser, allowlist, forbidden) in [
        (
            "chrome",
            json!(["chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/"]),
            "allowed_extensions",
        ),
        (
            "firefox",
            json!(["native-test@example.com"]),
            "allowed_origins",
        ),
    ] {
        let path = manifest_path(browser, Scope::User, name).unwrap();
        let manifest: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(manifest["name"], name);
        assert_eq!(manifest["description"], "A simulated host");
        assert_eq!(manifest["path"], executable.to_str().unwrap());
        assert_eq!(manifest["type"], "stdio");
        let key = if browser == "chrome" {
            "allowed_origins"
        } else {
            "allowed_extensions"
        };
        assert_eq!(manifest[key], allowlist);
        assert!(manifest.get(forbidden).is_none());
        assert_eq!(manifest.as_object().unwrap().len(), 5);
    }

    remove(name, &browsers, Scope::User).unwrap();
}
