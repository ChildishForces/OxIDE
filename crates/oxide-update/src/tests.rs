use super::*;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}

fn artifact(platform: &str, kind: Kind, from: Option<&str>) -> Artifact {
    Artifact {
        platform: platform.into(),
        kind,
        from: from.map(v),
        url: format!("https://example.invalid/{platform}"),
        size: 3,
        sha256: "00".into(),
        min_os: None,
    }
}

fn release(version: &str, artifacts: Vec<Artifact>) -> Release {
    Release {
        version: v(version),
        date: "2026-12-09".into(),
        notes: format!("# {version}\n"),
        artifacts,
    }
}

fn mac(version: &str) -> Release {
    release(version, vec![artifact("macos-aarch64", Kind::Full, None)])
}

/// A key pair, its public half in base64 as the app holds it.
fn key() -> (Ed25519KeyPair, String) {
    let doc = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let pair = Ed25519KeyPair::from_pkcs8(doc.as_ref()).unwrap();
    let public = BASE64.encode(pair.public_key().as_ref());
    (pair, public)
}

fn signed(feed: &Feed, pair: &Ed25519KeyPair) -> (String, String) {
    let json = feed.to_json();
    let sig = BASE64.encode(pair.sign(json.as_bytes()).as_ref());
    (json, sig)
}

#[test]
fn a_signed_feed_reads_back() {
    let (pair, public) = key();
    let mut feed = Feed::new(Channel::Stable);
    feed.add(mac("0.3.0")).unwrap();
    let (json, sig) = signed(&feed, &pair);
    let back = verify(
        json.as_bytes(),
        &format!("{sig}\n"),
        &[&public],
        Channel::Stable,
    )
    .unwrap();
    assert_eq!(back, feed);
}

#[test]
fn a_feed_is_refused_unless_a_held_key_signed_it_unchanged() {
    let (pair, public) = key();
    let (_, other) = key();
    let mut feed = Feed::new(Channel::Stable);
    feed.add(mac("0.3.0")).unwrap();
    let (json, sig) = signed(&feed, &pair);
    let s = Channel::Stable;
    assert_eq!(verify(json.as_bytes(), &sig, &[], s), Err(Error::NoKeys));
    assert_eq!(
        verify(json.as_bytes(), &sig, &[&other], s),
        Err(Error::NotSigned)
    );
    // Either of two held keys (a rotation).
    assert!(verify(json.as_bytes(), &sig, &[&other, &public], s).is_ok());
    // One byte changed.
    let tampered = json.replace("0.3.0", "0.3.1");
    assert_eq!(
        verify(tampered.as_bytes(), &sig, &[&public], s),
        Err(Error::NotSigned)
    );
    assert_eq!(
        verify(json.as_bytes(), "not base64!", &[&public], s),
        Err(Error::BadSignature)
    );
    assert_eq!(
        verify(json.as_bytes(), "AAAA", &[&public], s),
        Err(Error::BadSignature)
    );
}

#[test]
fn one_channels_feed_is_refused_in_anothers_place() {
    let (pair, public) = key();
    let feed = Feed::new(Channel::Eap);
    let (json, sig) = signed(&feed, &pair);
    assert_eq!(
        verify(json.as_bytes(), &sig, &[&public], Channel::Stable),
        Err(Error::WrongChannel {
            expected: Channel::Stable,
            found: Channel::Eap
        })
    );
}

#[test]
fn releases_are_kept_newest_first_replaced_and_capped() {
    let mut feed = Feed::new(Channel::Eap);
    for minor in 0..25 {
        feed.add(mac(&format!("0.{minor}.0"))).unwrap();
    }
    feed.add(mac("0.24.0-rc.1")).unwrap();
    assert_eq!(feed.releases.len(), MAX_RELEASES);
    assert_eq!(feed.releases[0].version, v("0.24.0"));
    assert_eq!(feed.releases[1].version, v("0.24.0-rc.1"));
    assert_eq!(feed.releases.last().unwrap().version, v("0.6.0"));
    let mut again = release("0.24.0", vec![]);
    again.notes = "new notes".into();
    feed.add(again).unwrap();
    assert_eq!(feed.releases.len(), MAX_RELEASES);
    assert_eq!(feed.releases[0].notes, "new notes");
}

#[test]
fn stable_refuses_a_prerelease() {
    let mut feed = Feed::new(Channel::Stable);
    assert!(feed.add(mac("0.3.0-rc.1")).is_err());
    assert!(feed.releases.is_empty());
}

#[test]
fn the_update_is_the_newest_newer_release_for_the_platform() {
    let mut feed = Feed::new(Channel::Eap);
    feed.add(mac("0.2.0")).unwrap();
    feed.add(mac("0.3.0")).unwrap();
    // The newest is Windows-only: not offered to a Mac.
    feed.add(release(
        "0.4.0",
        vec![artifact("windows-x86_64", Kind::Full, None)],
    ))
    .unwrap();
    feed.add(mac("0.3.1-rc.1")).unwrap();
    let mac_ = "macos-aarch64";
    let u = feed.update(&v("0.2.0"), mac_, None).unwrap();
    assert_eq!(u.release.version, v("0.3.1-rc.1"));
    // Nothing newer: nothing; never a downgrade.
    assert!(feed.update(&v("0.3.1-rc.1"), mac_, None).is_none());
    assert!(feed.update(&v("0.9.0"), mac_, None).is_none());
    // Ignoring 0.3.1-rc.1 ignores it and everything older.
    assert!(
        feed.update(&v("0.2.0"), mac_, Some(&v("0.3.1-rc.1")))
            .is_none()
    );
    assert_eq!(
        feed.update(&v("0.2.0"), mac_, Some(&v("0.3.0")))
            .unwrap()
            .release
            .version,
        v("0.3.1-rc.1")
    );
}

#[test]
fn leaving_eap_waits_for_a_newer_stable_release() {
    let mut stable = Feed::new(Channel::Stable);
    stable.add(mac("0.3.0")).unwrap();
    // On 0.3.1-rc.1, switched to Stable: 0.3.0 is older.
    assert!(
        stable
            .update(&v("0.3.1-rc.1"), "macos-aarch64", None)
            .is_none()
    );
    stable.add(mac("0.3.1")).unwrap();
    assert_eq!(
        stable
            .update(&v("0.3.1-rc.1"), "macos-aarch64", None)
            .unwrap()
            .release
            .version,
        v("0.3.1")
    );
}

#[test]
fn a_patch_is_offered_only_from_the_running_version() {
    let mut feed = Feed::new(Channel::Stable);
    feed.add(release(
        "0.4.0",
        vec![
            artifact("macos-aarch64", Kind::Patch, Some("0.3.0")),
            artifact("macos-aarch64", Kind::Patch, Some("0.3.1")),
            artifact("macos-aarch64", Kind::Full, None),
        ],
    ))
    .unwrap();
    let u = feed.update(&v("0.3.1"), "macos-aarch64", None).unwrap();
    assert_eq!(u.full.kind, Kind::Full);
    assert_eq!(u.patch.unwrap().from, Some(v("0.3.1")));
    let u = feed.update(&v("0.2.0"), "macos-aarch64", None).unwrap();
    assert!(u.patch.is_none());
    // Patches without a full download aren't offered.
    let mut only = Feed::new(Channel::Stable);
    only.add(release(
        "0.4.0",
        vec![artifact("macos-aarch64", Kind::Patch, Some("0.3.1"))],
    ))
    .unwrap();
    assert!(only.update(&v("0.3.1"), "macos-aarch64", None).is_none());
}

#[test]
fn the_format_is_as_published() {
    let mut feed = Feed::new(Channel::Stable);
    let mut r = mac("0.3.0");
    r.artifacts[0].min_os = Some("14.0".into());
    r.artifacts
        .push(artifact("macos-aarch64", Kind::Patch, Some("0.2.1")));
    feed.add(r).unwrap();
    let json = feed.to_json();
    assert!(json.ends_with("}\n"));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["channel"], "stable");
    let a = &value["releases"][0]["artifacts"];
    assert_eq!(a[0]["kind"], "full");
    assert_eq!(a[0]["min_os"], "14.0");
    assert!(a[0].get("from").is_none());
    assert_eq!(a[1]["kind"], "patch");
    assert_eq!(a[1]["from"], "0.2.1");
    assert_eq!(value["releases"][0]["version"], "0.3.0");
    assert_eq!(Feed::parse(json.as_bytes()).unwrap(), feed);
}

#[test]
fn a_file_is_checked_by_size_and_hash() {
    let dir = std::env::temp_dir().join(format!("oxide-update-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a");
    std::fs::write(&path, b"abc").unwrap();
    let mut a = artifact("macos-aarch64", Kind::Full, None);
    // SHA-256 of "abc".
    a.sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into();
    assert!(a.check_file(&path).unwrap());
    a.size = 4;
    assert!(!a.check_file(&path).unwrap());
    a.size = 3;
    a.sha256.replace_range(0..2, "00");
    assert!(!a.check_file(&path).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn channels_and_platform() {
    assert_eq!(Channel::from_id("eap"), Some(Channel::Eap));
    assert_eq!(Channel::from_id("nightly"), None);
    assert_eq!(Channel::Stable.feed_file(), "stable.json");
    assert!(platform().contains('-'));
}
