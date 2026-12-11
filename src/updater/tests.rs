use super::*;
use serde_json::json;

fn release(tag: &str) -> GithubRelease {
    serde_json::from_value(json!({
        "tag_name": tag, "draft": false, "prerelease": false,
        "assets": [
            {"name": "VeloDB-v1.10.0-macos-x86_64.dmg", "size": 42},
            {"name": "VeloDB-v1.9.0-macos-arm64.dmg", "size": 42},
            {"name": "VeloDB-v1.10.0-macos-arm64.dmg", "size": 42}
        ]
    }))
    .unwrap()
}

#[test]
fn selects_only_the_exact_release_and_platform_asset() {
    let current = Version::new(1, 9, 0);
    let update = newer_release(release("v1.10.0"), &current, Some("macos-arm64"))
        .unwrap()
        .unwrap();
    assert_eq!(update.asset.unwrap().name, "VeloDB-v1.10.0-macos-arm64.dmg");
    let update = newer_release(release("v1.10.0"), &current, Some("macos-x86_64"))
        .unwrap()
        .unwrap();
    assert_eq!(update.asset.unwrap().name, "VeloDB-v1.10.0-macos-x86_64.dmg");
    assert!(newer_release(release("v1.10.0"), &current, None)
        .unwrap()
        .unwrap()
        .asset
        .is_none());
    assert!(newer_release(release("v1.11.0"), &current, Some("macos-arm64"))
        .unwrap()
        .unwrap()
        .asset
        .is_none());
}

#[test]
fn offers_only_a_newer_published_stable_version() {
    let current = Version::new(1, 9, 0);
    for tag in ["v1.9.0", "v1.8.9", "v2.0.0-rc.1"] {
        assert!(newer_release(release(tag), &current, Some("macos-arm64"))
            .unwrap()
            .is_none());
    }
    let mut draft = release("v1.10.0");
    draft.draft = true;
    assert!(newer_release(draft, &current, Some("macos-arm64"))
        .unwrap()
        .is_none());
    let mut preview = release("v1.10.0");
    preview.prerelease = true;
    assert!(newer_release(preview, &current, Some("macos-arm64"))
        .unwrap()
        .is_none());
    assert!(newer_release(release("invalid"), &current, Some("macos-arm64")).is_err());
}

#[test]
fn parses_latest_manifest_with_bare_sha256_and_url() {
    let hex = "ac7f662631601efdc60de6aca8a65807c6b22613eb4f4406d5f2eac546154d83";
    let payload = serde_json::to_vec(&json!({
        "version": "0.6.0",
        "tag": "v0.6.0",
        "releaseUrl": "https://github.com/tyuan511/VeloDB/releases/tag/v0.6.0",
        "assets": [{
            "name": "VeloDB-v0.6.0-macos-arm64.dmg",
            "size": 14713010,
            "sha256": hex,
            "url": "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg"
        }]
    }))
    .unwrap();

    let rel = parse_latest_manifest_json(
        DEFAULT_REPOSITORY,
        &payload,
        &Version::new(0, 5, 1),
        Some("macos-arm64"),
    )
    .unwrap()
    .unwrap();

    assert_eq!(rel.version, Version::new(0, 6, 0));
    let asset = rel.asset.unwrap();
    assert_eq!(asset.normalized_sha256().unwrap(), hex::decode(hex).unwrap());
    assert_eq!(
        asset.canonical_url(DEFAULT_REPOSITORY, &rel.version),
        "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg"
    );
}

#[test]
fn parses_ungh_release_and_derives_asset_name() {
    let payload = serde_json::to_vec(&json!({
        "release": {
            "tag": "v0.6.0",
            "assets": [{
                "size": 12345,
                "downloadUrl": "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg"
            }]
        }
    }))
    .unwrap();

    let rel = parse_ungh_release_json(
        DEFAULT_REPOSITORY,
        &payload,
        &Version::new(0, 5, 1),
        Some("macos-arm64"),
    )
    .unwrap()
    .unwrap();
    let asset = rel.asset.unwrap();
    assert_eq!(asset.name, "VeloDB-v0.6.0-macos-arm64.dmg");
    assert!(asset.normalized_sha256().is_none());
}

#[test]
fn apply_mirror_routes_orders_candidates_correctly() {
    let base_release = Release {
        version: Version::new(0, 6, 0),
        repository: DEFAULT_REPOSITORY.to_owned(),
        asset: Some(Asset {
            name: "VeloDB-v0.6.0-macos-arm64.dmg".into(),
            size: 100,
            digest: None,
            browser_download_url: Some(
                "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg".into(),
            ),
            mirror_urls: Vec::new(),
        }),
    };

    // Direct reachable + auto mirrors: direct stays primary, mirrors are backups.
    let mut direct_auto = base_release.clone();
    apply_mirror_routes(&mut direct_auto, None, true);
    let candidates = direct_auto
        .asset
        .as_ref()
        .unwrap()
        .download_candidates(DEFAULT_REPOSITORY, &direct_auto.version);
    assert_eq!(
        candidates,
        vec![
            "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
            "https://ghfast.top/https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
            "https://gh-proxy.com/https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
        ]
    );

    // Mirror preferred: working mirror becomes primary, direct becomes final fallback.
    let mut via_mirror = base_release.clone();
    apply_mirror_routes(&mut via_mirror, Some("https://gh-proxy.com"), true);
    let mirror_candidates = via_mirror
        .asset
        .as_ref()
        .unwrap()
        .download_candidates(DEFAULT_REPOSITORY, &via_mirror.version);
    assert_eq!(
        mirror_candidates,
        vec![
            "https://gh-proxy.com/https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
            "https://ghfast.top/https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
            "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
        ]
    );

    // DirectOnly: no mirrors attached.
    let mut direct_only = base_release;
    apply_mirror_routes(&mut direct_only, None, false);
    assert!(direct_only.asset.unwrap().mirror_urls.is_empty());
}

#[test]
fn prefers_velodeck_asset_over_legacy_velodb_asset() {
    let current = Version::new(1, 9, 0);
    let rel: GithubRelease = serde_json::from_value(json!({
        "tag_name": "v1.10.0",
        "draft": false,
        "prerelease": false,
        "assets": [
            {"name": "VeloDB-v1.10.0-macos-arm64.dmg", "size": 42},
            {"name": "VeloDeck-v1.10.0-macos-arm64.dmg", "size": 42}
        ]
    }))
    .unwrap();
    let update = newer_release(rel, &current, Some("macos-arm64"))
        .unwrap()
        .unwrap();
    assert_eq!(update.asset.unwrap().name, "VeloDeck-v1.10.0-macos-arm64.dmg");
}
