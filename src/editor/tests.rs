use super::*;

fn ed(text: &str) -> Editor {
    let mut e = Editor::default();
    e.insert(text);
    e
}

#[test]
fn insert_move_delete() {
    let mut e = ed("hello world");
    e.word_left(false);
    assert_eq!(e.cursor(), 6);
    e.insert("big ");
    assert_eq!(e.text, "hello big world");
    e.backspace(Unit::Word);
    assert_eq!(e.text, "hello world");
    e.doc_end(false);
    e.backspace(Unit::Char);
    assert_eq!(e.text, "hello worl");
}

#[test]
fn selection_and_undo() {
    let mut e = ed("abc");
    e.left(true);
    e.left(true);
    assert_eq!(e.selected_text(), Some("bc"));
    e.insert("Z");
    assert_eq!(e.text, "aZ");
    e.undo();
    assert_eq!(e.text, "abc");
    e.redo();
    assert_eq!(e.text, "aZ");
}

#[test]
fn unicode_and_utf16() {
    let mut e = ed("héllo 😀");
    e.left(false);
    assert_eq!(&e.text[e.cursor()..], "😀");
    assert_eq!(e.range_to_utf16(&(0..e.text.len())), 0..8);
    assert_eq!(e.range_from_utf16(&(6..8)), 7..11);
    e.select_word_at(2);
    assert_eq!(e.selected_text(), Some("héllo"));
}

#[test]
fn ime_composition() {
    let mut e = ed("a");
    e.ime_replace_and_mark(None, "k", None);
    assert_eq!(e.ime_marked(), Some(1..2));
    e.ime_replace_and_mark(None, "か", None);
    assert_eq!(e.text, "aか");
    e.ime_replace(None, "火");
    assert_eq!(e.text, "a火");
    assert_eq!(e.ime_marked(), None);
}

/// In the prompt a `MARK…MARK` token is one piece: the caret never lands
/// inside it, and one backspace or delete takes all of it.
#[test]
fn tokens_are_whole() {
    let token = format!("{MARK}Pasted image 1.png{MARK}");
    let mut e = Editor::prompt();
    e.insert(&format!("see {token} ok"));
    let t = 4..4 + token.len();
    assert_eq!(e.tokens(), [t.clone()]);

    // Arrows and word moves step over it; a click inside lands on the nearer edge.
    e.move_to(t.end);
    e.left(false);
    assert_eq!(e.cursor(), t.start);
    e.right(false);
    assert_eq!(e.cursor(), t.end);
    e.word_left(false);
    assert_eq!(e.cursor(), t.start);
    e.word_right(false);
    assert_eq!(e.cursor(), t.end);
    e.move_to(t.start + 5);
    assert_eq!(e.cursor(), t.start);
    e.move_to(t.end - 5);
    assert_eq!(e.cursor(), t.end);

    // Selecting into it takes all of it.
    e.move_to(0);
    for _ in 0..5 {
        e.right(true);
    }
    assert_eq!(e.selected_text(), Some(format!("see {token}").as_str()));
    e.select_word_at(t.start + 6);
    assert_eq!(e.selected_text(), Some(token.as_str()));

    // Backspace from after it, or delete from before it, removes it whole; undo brings it back.
    e.move_to(t.end);
    e.backspace(Unit::Char);
    assert_eq!(e.text, "see  ok");
    e.undo();
    e.move_to(t.start);
    e.delete(Unit::Char);
    assert_eq!(e.text, "see  ok");
    e.undo();
    assert_eq!(e.text, format!("see {token} ok"));

    // Other editors (code files) treat the marks as plain characters.
    let mut code = ed(&format!("a{MARK}b{MARK}"));
    assert!(code.tokens().is_empty());
    code.left(false);
    assert_eq!(code.cursor(), code.text.len() - MARK.len_utf8());
}
