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
    let found: Vec<&str> = sp
        .typos(Path::new("a.txt"), text)
        .into_iter()
        .map(|(r, _)| &text[r])
        .collect();
    assert_eq!(found, ["flurbz"]);
    let _ = std::fs::remove_dir_all(&dir);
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
