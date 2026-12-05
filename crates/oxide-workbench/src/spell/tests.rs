use super::*;

fn texts(text: &str) -> Vec<&str> {
    words(text).into_iter().map(|r| &text[r]).collect()
}

#[test]
fn words_split_as_identifiers_and_skip_links_and_paths() {
    assert_eq!(
        texts("parseHTTPResponse snake_case_name MAX_LEN v2beta don't"),
        [
            "parse", "HTTP", "Response", "snake", "case", "name", "MAX", "LEN", "v", "beta",
            "don't"
        ]
    );
    assert!(
        texts("see https://exmaple.com and a@b.com or src/mian.rs or std.io")
            .iter()
            .all(|w| ["see", "and", "or"].contains(w))
    );
    // Offsets are bytes, past other scripts.
    let t = "héllo wörld recieve";
    let r = words(t);
    assert_eq!(&t[r[2].clone()], "recieve");
}

#[test]
fn distances_and_suggestions() {
    let d = |a: &str, b: &str| {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        distance(&a, &b, 2)
    };
    assert_eq!(d("recieve", "receive"), Some(1));
    assert_eq!(d("teh", "the"), Some(1));
    assert_eq!(d("kitten", "sitting"), None);
    let extra = Dictionary::default();
    let s = suggest(bundled(), &extra, "Recieve");
    assert_eq!(s.first().map(String::as_str), Some("Receive"), "{s:?}");
    assert!(suggest(bundled(), &extra, "occured").contains(&"occurred".to_string()));
    assert_eq!(same_case("TEH", "the"), "THE");
}

#[test]
fn a_text_files_typos_and_the_users_words() {
    let sp = Spelling::new();
    let text = "This sentense has a typo, and HTTP is fine.\nThe frobnicator is ours.\n";
    let found: Vec<&str> = sp
        .typos(Path::new("notes.txt"), text)
        .into_iter()
        .map(|(r, _)| &text[r])
        .collect();
    assert_eq!(found, ["sentense", "frobnicator"]);
    sp.0.write().unwrap().words.insert("frobnicator".into());
    let found = sp.typos(Path::new("notes.txt"), text);
    assert_eq!(found.len(), 1);
    // Files of no grammar and no text: nothing.
    assert!(sp.typos(Path::new("data.bin"), text).is_empty());
}

#[test]
fn fixes_change_rename_and_save() {
    let sp = Spelling::new();
    let text = "let recieveCount = 1;";
    let r = 4..11;
    let f = sp.found(
        text,
        r.clone(),
        Region::Name,
        "recieve",
        &Dictionary::default(),
    );
    assert_eq!(f.message, "Typo: In word 'recieve'");
    assert_eq!(f.fixes[0].title, "Typo: Rename to 'receiveCount'");
    match &f.fixes[0].action {
        FixAction::Rename(range, new) => {
            assert_eq!((range.clone(), new.as_str()), (4..16, "receiveCount"))
        }
        _ => panic!(),
    }
    let f = sp.found(text, r, Region::Comment, "recieve", &Dictionary::default());
    assert_eq!(f.fixes[0].title, "Typo: Change to 'receive'");
    let save = f
        .fixes
        .iter()
        .find(|x| x.title == "Save 'recieve' to project-level dictionary")
        .unwrap();
    if let FixAction::Run(run) = &save.action {
        run();
    }
    assert_eq!(sp.take_saves(), [("recieve".to_string(), true)]);
    assert!(sp.known("Recieve", &Dictionary::default()));
}

#[test]
fn custom_dictionaries_plain_or_hunspell() {
    let dir = std::env::temp_dir().join(format!("oxide-spell-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("words.dic"), "zorbling\nquuxify\n").unwrap();
    std::fs::write(dir.join("h.dic"), "1\nflurb/S\n").unwrap();
    std::fs::write(dir.join("h.aff"), "SFX S Y 1\nSFX S 0 s .\n").unwrap();
    let sp = Spelling::new();
    sp.0.write().unwrap().dictionaries = vec![dir.join("words.dic"), dir.join("h.dic")];
    let text = "zorbling quuxify flurbs flurbz\n";
    let typos = |sp: &Spelling| -> Vec<String> {
        sp.typos(Path::new("a.txt"), text)
            .into_iter()
            .map(|(r, _)| text[r].to_string())
            .collect()
    };
    // Not read until a worker reads them (D-723): checking never waits
    // for the disk.
    assert!(!sp.extra_loaded());
    assert_eq!(typos(&sp), ["zorbling", "quuxify", "flurbs", "flurbz"]);
    sp.reload_if_changed(false);
    assert!(sp.extra_loaded());
    assert_eq!(typos(&sp), ["flurbz"]);
    // The files gone: what was read stays until a worker looks again.
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(typos(&sp), ["flurbz"]);
    sp.reload_if_changed(false);
    assert_eq!(typos(&sp).len(), 4);
}

/// D-723: settings naming dictionaries have them read on a worker, which
/// calls back when they're in; the languages' words join them.
#[test]
fn dictionaries_and_language_words_load_on_a_worker() {
    let dir = std::env::temp_dir().join(format!("oxide-spell-w-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("w.dic"), "zorbling\n").unwrap();
    let sp = Spelling::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    sp.set_on_reload(Arc::new(move || {
        let _ = tx.lock().unwrap().send(());
    }));
    sp.set_language_words(vec!["# A language's.\nfrobnicate\n"]);
    rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    let mut s = crate::settings::Settings::new(crate::settings::platform());
    s.set_global_value(
        DICTIONARIES_KEY,
        Some(serde_json::json!([dir.join("w.dic").display().to_string()])),
    );
    sp.apply(&s);
    rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    let text = "frobnicate zorbling blorptastic\n";
    let found: Vec<&str> = sp
        .typos(Path::new("a.txt"), text)
        .into_iter()
        .map(|(r, _)| &text[r])
        .collect();
    assert_eq!(found, ["blorptastic"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// D-728: hexadecimal numbers, hashes and UUIDs aren't words.
#[test]
fn hex_hashes_and_uuids_are_left_alone() {
    let t = "0xdeadbeef 0XFFu32 a3f9c2e1 550e8400-e29b-41d4-a716-446655440000 deadbeef sha256 base64Encode";
    assert_eq!(texts(t), ["deadbeef", "sha", "base", "Encode"]);
}

/// The pass's cost on a 5,000-line file of prose (D-727's numbers).
#[test]
fn a_big_file_is_quick() {
    let sp = Spelling::new();
    bundled();
    let line = "The quick brown fox jumps over the lazy dog and recieves a sentense.\n";
    let text = line.repeat(5000);
    let t = std::time::Instant::now();
    let found = sp.typos(Path::new("big.txt"), &text);
    let took = t.elapsed();
    assert_eq!(found.len(), 10_000);
    eprintln!("5,000 lines: {} typos in {took:?}", found.len());
}

/// The two bundled Englishes: each knows its own spellings only.
#[test]
fn american_and_british_english() {
    let (us, gb) = (dictionary(English::American), dictionary(English::British));
    for (american, british) in [
        ("color", "colour"),
        ("organize", "organise"),
        ("center", "centre"),
        ("canceled", "cancelled"),
        ("catalog", "catalogue"),
    ] {
        assert!(us.contains(american) && !us.contains(british), "{american}");
        assert!(gb.contains(british) && !gb.contains(american), "{british}");
    }
    // Both know the words they share, and OxIDE's programming words.
    for w in ["program", "dialog", "receive", "stdout"] {
        assert!(us.contains(w) && gb.contains(w), "{w}");
    }
    assert!(suggest(gb, &Dictionary::default(), "colur").contains(&"colour".to_string()));
    assert_eq!(English::from_setting("en_GB"), English::British);
    assert_eq!(English::from_setting("en_US"), English::American);
    // Tests' interface is English (US).
    assert_eq!(English::from_setting(""), English::American);
}
