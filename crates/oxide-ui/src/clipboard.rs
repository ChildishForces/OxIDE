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

/// The clipboard's text, if it holds any.
pub fn get() -> Option<String> {
    #[cfg(not(test))]
    return CLIPBOARD.with(|c| c.borrow_mut().as_mut()?.get_text().ok());
    #[cfg(test)]
    return FAKE.with(|c| c.borrow().clone());
}

/// Put `text` on the clipboard.
pub fn set(text: &str) {
    #[cfg(not(test))]
    CLIPBOARD.with(|c| {
        if let Some(cb) = c.borrow_mut().as_mut() {
            let _ = cb.set_text(text.to_string());
        }
    });
    #[cfg(test)]
    FAKE.with(|c| *c.borrow_mut() = Some(text.to_string()));
}
