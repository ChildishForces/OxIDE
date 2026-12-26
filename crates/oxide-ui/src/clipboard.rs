//! The system clipboard for text fields (D-194). Tests use a stand-in, so
//! they never touch the real one.

#[cfg(not(test))]
thread_local! {
    static CLIPBOARD: std::cell::RefCell<Option<arboard::Clipboard>> =
        std::cell::RefCell::new(arboard::Clipboard::new().ok());
}

#[cfg(test)]
thread_local! {
    static FAKE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

thread_local! {
    /// Other crates' tests (D-647): this thread's stand-in, once asked
    /// for, so they never touch the real clipboard.
    static STAND_IN: std::cell::RefCell<Option<Option<String>>> =
        const { std::cell::RefCell::new(None) };
    /// The files on that stand-in.
    static STAND_IN_FILES: std::cell::RefCell<Vec<std::path::PathBuf>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// From now on this thread's clipboard is a stand-in (for other crates'
/// tests, which share the real one with the user and run in parallel).
pub fn stand_in_for_tests() {
    STAND_IN.with(|s| s.borrow_mut().get_or_insert(None).take());
    STAND_IN_FILES.with(|f| f.borrow_mut().clear());
}

/// Whether this thread's clipboard is a stand-in.
pub fn is_stand_in() -> bool {
    STAND_IN.with(|s| s.borrow().is_some())
}

/// A stand-in holding `files`, as if they'd been copied in the Finder.
pub fn stand_in_files_for_tests(files: Vec<std::path::PathBuf>) {
    stand_in_for_tests();
    STAND_IN_FILES.with(|f| *f.borrow_mut() = files);
}

/// The clipboard's text, if it holds any.
pub fn get() -> Option<String> {
    if let Some(v) = STAND_IN.with(|s| s.borrow().clone()) {
        return v;
    }
    #[cfg(not(test))]
    return CLIPBOARD.with(|c| c.borrow_mut().as_mut()?.get_text().ok());
    #[cfg(test)]
    return FAKE.with(|c| c.borrow().clone());
}

/// Files on the clipboard (copied in the Finder), if any (D-285).
pub fn files() -> Vec<std::path::PathBuf> {
    if is_stand_in() {
        return STAND_IN_FILES.with(|f| f.borrow().clone());
    }
    #[cfg(not(test))]
    return CLIPBOARD
        .with(|c| c.borrow_mut().as_mut()?.get().file_list().ok())
        .unwrap_or_default();
    #[cfg(test)]
    return Vec::new();
}

/// Put `text` on the clipboard.
pub fn set(text: &str) {
    let stood_in = STAND_IN.with(|s| {
        let mut s = s.borrow_mut();
        match s.as_mut() {
            Some(v) => {
                *v = Some(text.to_string());
                true
            }
            None => false,
        }
    });
    if stood_in {
        STAND_IN_FILES.with(|f| f.borrow_mut().clear());
        return;
    }
    #[cfg(not(test))]
    CLIPBOARD.with(|c| {
        if let Some(cb) = c.borrow_mut().as_mut() {
            let _ = cb.set_text(text.to_string());
        }
    });
    #[cfg(test)]
    FAKE.with(|c| *c.borrow_mut() = Some(text.to_string()));
}
