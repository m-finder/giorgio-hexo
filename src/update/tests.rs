use super::*;
use crate::Preferences;

fn example() -> GithubRelease {
    let name = package_name("1.10.0", env::consts::OS, env::consts::ARCH).unwrap();
    let digest = format!("sha256:{}", hex::encode(Sha256::digest(b"abc")));
    serde_json::from_value(serde_json::json!({
        "tag_name": "v1.10.0", "draft": false, "prerelease": false,
        "assets": [
            {"name":"wrong.zip", "size":3},
            {"name":name, "size":3, "digest":digest}
        ]
    }))
    .unwrap()
}

#[test]
fn automatic_checks_run_once_per_local_day_and_manual_checks_can_repeat() {
    let today = "2026-12-31";
    assert!(State::Idle.should_check(false, None, today));
    assert!(!State::Idle.should_check(false, Some(today), today));
    assert!(State::Current.should_check(false, Some(today), "2027-01-01"));
    assert!(State::Current.should_check(true, Some(today), today));
    assert!(State::Failed(String::new()).should_check(true, Some(today), today));
    for state in [
        State::Checking,
        State::Downloading(50),
        State::Installing,
        State::Installed("app".into()),
    ] {
        assert!(!state.should_check(true, None, today));
        assert!(!state.should_check(false, None, today));
    }
}

#[test]
fn stable_versions_use_semver_and_the_exact_platform_package() {
    for (os, suffix) in [
        ("macos", "apple-darwin.dmg"),
        ("windows", "pc-windows-msvc.zip"),
        ("linux", "unknown-linux-gnu.tar.gz"),
    ] {
        for arch in ["x86_64", "aarch64"] {
            assert_eq!(
                package_name("1.10.0", os, arch).unwrap(),
                format!("giorgio-hexo-1.10.0-{arch}-{suffix}")
            );
        }
    }
    assert!(package_name("1.10.0", "linux", "arm").is_err());
    assert_eq!(
        example().select("1.9.9").unwrap().unwrap().version(),
        "1.10.0"
    );
    assert!(example().select("1.10.0").unwrap().is_none());
    assert!(example().select("2.0.0").unwrap().is_none());
    assert!(newer_package("1.10.0", "1.9.0").unwrap().is_some());
    assert!(newer_package("v1.10.0-beta.1", "1.9.0").unwrap().is_none());
    assert!(
        newer_package("v1.10.0+build.1", "1.10.0")
            .unwrap()
            .is_none()
    );
    assert!(newer_package("v1.10.0/other", "1.9.0").is_err());
    let mut release = example();
    release.draft = true;
    assert!(release.select("1.0.0").unwrap().is_none());
    let mut release = example();
    release.prerelease = true;
    assert!(release.select("1.0.0").unwrap().is_none());
    let mut release = example();
    release.assets.pop();
    assert!(release.select("1.0.0").is_err());
}

#[test]
fn saved_update_survives_relaunch_but_cannot_reinstall_or_use_other_paths() {
    let mut prefs: Preferences = serde_json::from_str(r#"{"dark":true}"#).unwrap();
    assert!(prefs.last_update_check.is_none());
    prefs.last_update_check = Some("2026-12-31".into());
    prefs.available_update = example().select("1.9.0").unwrap();
    let restored: Preferences =
        serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert_eq!(restored.dark, Some(true));
    assert_eq!(restored.last_update_check, prefs.last_update_check);
    let mut release = restored.available_update.unwrap();
    assert!(release.validate("1.9.0").is_ok());
    assert!(release.validate("1.10.0").is_err());
    release.asset.name = "../other".into();
    assert!(release.validate("1.9.0").is_err());
}

#[test]
fn only_accepts_complete_packages_with_matching_sha256() {
    let mut release = example().select("1.9.0").unwrap().unwrap();
    let mut output = Vec::new();
    let mut progress = Vec::new();
    release
        .copy_verified(&b"abc"[..], &mut output, |n| progress.push(n))
        .unwrap();
    assert_eq!(output, b"abc");
    assert_eq!(progress, [100]);
    for invalid in ["ab", "abd", "abcd"] {
        assert!(
            release
                .copy_verified(invalid.as_bytes(), std::io::sink(), |_| {})
                .is_err()
        );
    }
    for invalid in [None, Some("sha256:bad".into()), Some("md5:1234".into())] {
        release.asset.digest = invalid;
        assert!(release.validate("1.9.0").is_err());
    }
}

#[gpui::test]
fn settings_show_the_update_and_allow_retry_after_invalid_download(cx: &mut gpui::TestAppContext) {
    use gpui::{AppContext, VisualTestContext};

    cx.update(gpui_kit::init);
    let mut workspace = None;
    let parent = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Workspace::new(Preferences::default(), window, cx));
        workspace = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let workspace = workspace.unwrap();
    parent
        .update(cx, |_, window, cx| {
            workspace.update(cx, |_, cx| crate::ui::open_settings(window, cx));
        })
        .unwrap();
    cx.run_until_parked();
    let settings = cx
        .windows()
        .into_iter()
        .find(|w| w.window_id() != parent.window_id())
        .unwrap();
    let mut visual = VisualTestContext::from_window(settings, cx);
    visual.update(|window, cx| window.draw(cx).clear(cx));
    assert!(visual.debug_bounds("check-update").is_some());
    assert!(visual.debug_bounds("install-update").is_none());
    workspace.update(cx, |this, cx| {
        let mut update = example().select("1.9.0").unwrap().unwrap();
        update.asset.digest = None;
        this.prefs.available_update = Some(update);
        cx.notify();
    });
    visual.update(|window, cx| window.draw(cx).clear(cx));
    let check = visual.debug_bounds("check-update").unwrap();
    let install = visual.debug_bounds("install-update").unwrap();
    assert!(check.right() <= install.left());
    assert!(install.right() <= gpui::px(400.) && install.bottom() <= gpui::px(270.));
    visual.simulate_click(install.center(), Default::default());
    visual.run_until_parked();
    cx.read(|cx| assert!(matches!(workspace.read(cx).update, State::Failed(_))));
    visual.update(|window, cx| window.draw(cx).clear(cx));
    assert!(visual.debug_bounds("install-update").is_some());
    parent
        .update(cx, |_, window, cx| {
            workspace.update(cx, |this, cx| {
                this.update = State::Installing;
                assert!(!this.can_close(window, cx));
                cx.notify();
            });
        })
        .unwrap();
    visual.update(|window, cx| window.draw(cx).clear(cx));
    assert!(visual.debug_bounds("install-update").is_none());
    assert!(visual.debug_bounds("check-update").is_none());
}
