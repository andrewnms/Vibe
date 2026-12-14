//! Tests for replaying transcripts, key bindings and layout.

use super::*;

#[cfg(test)]
mod replay_tests {
    use super::*;

    #[test]
    fn replay_restores_two_images_from_chunked_prompt_text() {
        let pixels = image::RgbaImage::from_pixel(2, 2, image::Rgba([100, 50, 25, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        pixels.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let data = compose::base64(png.get_ref());
        let mut turn = Turn::new(String::new(), false);
        for text in [
            "Compare this screenshot[@ima".to_owned(),
            format!("ge](data:image/png;base64,{data}) with this one[@image](data:image/png;base64,"),
            format!("{data})."),
        ] {
            turn.push_replayed_prompt(&json!({"type": "text", "text": text}));
        }
        compose::restore_prompt_images(&mut turn.prompt, &mut turn.attachments);

        assert_eq!(turn.prompt, "Compare this screenshot with this one.");
        assert_eq!(turn.attachments.len(), 2);
        for (i, attachment) in turn.attachments.iter().enumerate() {
            assert_eq!(attachment.name(), format!("Image {}", i + 1));
            let Attachment::Image { image, .. } = attachment else { panic!("expected image attachment") };
            assert_eq!(image::load_from_memory(&image.bytes).unwrap().to_rgba8(), pixels);
        }
    }

    #[test]
    fn replay_restores_an_earlier_chat_as_a_chip() {
        let transcript = "# Build sharing\n<!-- cwd: /work -->\n## You\n\nmake a link\n";
        let block = Attachment::Chat { title: "Build sharing".into(), text: transcript.into() }.content_block(std::path::Path::new("."));
        let sent = block["text"].as_str().unwrap();
        let prompt = format!("the earlier chat \"Build sharing\" it broke!!{sent}");

        let mut turn = Turn::new(String::new(), false);
        for chunk in [&prompt[..30], &prompt[30..]] {
            turn.push_replayed_prompt(&json!({"type": "text", "text": chunk}));
        }
        compose::restore_prompt_attachments(&mut turn.prompt, &mut turn.attachments);

        assert_eq!(turn.prompt, "the earlier chat \"Build sharing\" it broke!!");
        assert_eq!(turn.attachments.len(), 1);
        let Attachment::Chat { title, text } = &turn.attachments[0] else { panic!("expected chat attachment") };
        assert_eq!(title, "Build sharing");
        assert_eq!(text, transcript.trim_end());
    }

    #[test]
    fn replay_restores_each_earlier_chat_and_leaves_other_text_alone() {
        let block = |title: &str, text: &str| {
            Attachment::Chat { title: title.into(), text: text.into() }.content_block(std::path::Path::new("."))["text"].as_str().unwrap().to_string()
        };
        let mut turn = Turn::new(String::new(), false);
        turn.push_replayed_prompt(&json!({"type": "text", "text": format!(
            "one{}two{}",
            block("First", "# First\n\nhello\n"),
            block("Second", "# Second\n\nbye\n")
        )}));
        compose::restore_prompt_attachments(&mut turn.prompt, &mut turn.attachments);

        assert_eq!(turn.prompt, "onetwo");
        let names: Vec<_> = turn.attachments.iter().map(Attachment::name).collect();
        assert_eq!(names, ["First", "Second"]);

        // Text that only looks like the marker, without a whole block, stays put.
        let mut turn = Turn::new("For context, an earlier conversation, \"Broken\": nothing".into(), false);
        compose::restore_prompt_attachments(&mut turn.prompt, &mut turn.attachments);
        assert_eq!(turn.prompt, "For context, an earlier conversation, \"Broken\": nothing");
        assert!(turn.attachments.is_empty());
    }

    #[test]
    fn replay_restores_structured_image_and_hides_invalid_image_data() {
        let mut turn = Turn::new(String::new(), false);
        let image = json!({"type": "image", "mimeType": "image/png", "data": "aW1hZ2U="});
        turn.push_replayed_prompt(&image);
        assert!(turn.prompt.is_empty());
        assert_eq!(turn.attachments[0].content_block(std::path::Path::new(".")), image);

        turn.push_replayed_prompt(&json!({"type": "text", "text": "[@image](https://example.com/image.png) [@image](data:image/png;base64,invalid)"}));
        compose::restore_prompt_images(&mut turn.prompt, &mut turn.attachments);
        assert_eq!(turn.prompt, "[@image](https://example.com/image.png) [Image unavailable]");
        assert_eq!(turn.attachments.len(), 1);
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;

    /// In the file editor VS Code's keys win; elsewhere the usual ones do.
    #[test]
    fn editor_keys_take_precedence() {
        let keymap = gpui::Keymap::new(keymap::bindings(&Default::default()));
        let action = |keys: &str, ctx: &str| {
            let keys = if cfg!(target_os = "macos") { keys.to_string() } else { keys.replace("cmd-", "ctrl-") };
            let ks = [gpui::Keystroke::parse(&keys).unwrap()];
            let (found, _) = keymap.bindings_for_input(&ks, &[gpui::KeyContext::parse(ctx).unwrap()]);
            found.first().map(|b| b.action().name().to_string()).unwrap_or_default()
        };
        assert_eq!(action("cmd-/", "Kkode Code"), "kkode::ToggleComment");
        let block_comment = if cfg!(target_os = "linux") { "ctrl-shift-a" } else { "alt-shift-a" };
        assert_eq!(action(block_comment, "Kkode Code"), "kkode::ToggleBlockComment");
        assert_eq!(action(block_comment, "Kkode"), "");
        assert_eq!(action("cmd-enter", "Kkode Code"), "kkode::InsertLineBelow");
        assert_eq!(action("cmd-enter", "Kkode"), "kkode::Submit");
        assert_eq!(action("tab", "Kkode Code"), "kkode::IndentLines");
        assert_eq!(action("shift-tab", "Kkode"), "kkode::CycleMode");
        assert_eq!(action("alt-up", "Kkode Code"), "kkode::MoveLineUp");
        assert_eq!(action("cmd-d", "Kkode Code"), "kkode::SelectNextOccurrence");
        assert_eq!(action(if cfg!(target_os = "macos") { "cmd-\\" } else { "ctrl-alt-\\" }, "KkodeTerm"), "kkode::SplitRight");
        assert_eq!(action(if cfg!(target_os = "macos") { "cmd-r" } else { "ctrl-shift-r" }, "Kkode"), "kkode::ToggleWorkspaceGrid");
        assert_eq!(action("cmd-3", "KkodeTerm"), "kkode::Workspace3");
        assert_eq!(action("ctrl-r", "KkodeTerm"), "", "ctrl-r is the shell's history search");
        assert_eq!(action(if cfg!(target_os = "macos") { "cmd-w" } else { "ctrl-f4" }, "Kkode Code"), "kkode::CloseWorkspace");
    }

    /// A changed shortcut replaces the default one.
    #[test]
    fn overrides_take_effect() {
        let mut o = keymap::Overrides::default();
        o.insert("ToggleComment".into(), vec!["cmd-shift-7".into()]);
        let keymap = gpui::Keymap::new(keymap::bindings(&o));
        let ctx = [gpui::KeyContext::parse("Kkode Code").unwrap()];
        let find = |k: &str| {
            let (b, _) = keymap.bindings_for_input(&[gpui::Keystroke::parse(k).unwrap()], &ctx);
            b.first().map(|b| b.action().name().to_string()).unwrap_or_default()
        };
        assert_eq!(find("cmd-shift-7"), "kkode::ToggleComment");
        assert_eq!(find("cmd-/"), "");
    }

    #[test]
    fn step_titles() {
        use serde_json::json;
        // Claude Code: the command is the title, the description says what it's for.
        let raw = json!({"command": "sed -n '1,5p' a.rs\nrg x", "description": "Find the key bindings"});
        assert_eq!(describe_tool("sed -n '1,5p' a.rs\nrg x", &raw), "Find the key bindings");
        // Without a description, only the first line of a long command.
        let raw = json!({"command": "python3 - <<'EOF'\nprint(1)\nEOF"});
        assert_eq!(describe_tool("python3 - <<'EOF'\nprint(1)\nEOF", &raw), "python3 - <<'EOF'");
        // OpenCode's lowercase tool names still get a capital.
        assert_eq!(describe_tool("read", &json!({"filePath": "src/a.rs"})), "Read src/a.rs");
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    /// The centred column stays clear of the rail at every width that shows it.
    #[test]
    fn column_clears_the_rail() {
        for pane in (200..1600).map(|w| w as f32) {
            let (content, _, rail_fits) = chat_columns(pane);
            let side = (pane - content) / 2.;
            assert!(side >= 20., "pane {pane}: {side}");
            assert!(!rail_fits || side > RAIL_X + RAIL_W, "pane {pane}: {side}");
        }
        // A chat beside a dock keeps at least 380, so it keeps its rail.
        assert!(chat_columns(380.).2);
        assert_eq!(chat_columns(1200.), (580., 220., true));
    }

    #[test]
    fn reading_column_never_exceeds_a_narrow_pane() {
        for pane in 0..400 {
            let pane = pane as f32;
            let (content, _, _) = chat_columns(pane);
            assert!(content >= 0. && content <= pane, "pane {pane}, content {content}");
        }
    }
}

#[cfg(test)]
mod composer_tests {
    use super::*;

    use crate::editor::MARK;

    fn image(name: &str) -> Mention {
        let image = std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, Vec::new()));
        Mention::image(Attachment::Image { name: name.into(), image })
    }

    /// The prompt as drawn: marks take no room.
    fn shown(e: &Editor) -> String {
        e.text.replace(MARK, "")
    }

    /// Picking a command or skill from the `/` menu keeps it where it was
    /// typed, shown as its bare name; the agent gets `/name` in that place.
    #[test]
    fn slash_command_stays_where_typed() {
        let pick = |e: &mut Editor, m: &Mention| {
            let (_, range) = compose::token_at(&e.text, e.cursor()).unwrap();
            e.insert_word(range, &m.token);
        };
        let skill = Mention::command(Kind::Skill, "dumbify", Some("Be simple.".into()));
        let review = Mention::command(Kind::Command, "review", None);
        let mut e = Editor::prompt();
        e.insert("use the /dum");
        pick(&mut e, &skill);
        e.insert("skill and /rev");
        pick(&mut e, &review);
        assert_eq!(shown(&e), "use the dumbify skill and review ");
        let names: Vec<_> = e.tokens().into_iter().map(|r| e.text[r].to_string()).collect();
        assert_eq!(names, [skill.token.clone(), review.token.clone()]);

        let (sent, extra) = Kkode::expand_mentions(vec![skill.clone(), review], &e.text, std::path::Path::new("/w"));
        assert_eq!(sent, "use the /dumbify skill and /review ");
        assert_eq!(extra.iter().map(Attachment::name).collect::<Vec<_>>(), ["Skill \"dumbify\""]);

        // Picked in the middle, it reuses the space that is already there.
        let mut e = Editor::prompt();
        e.insert("use the /dum skill");
        e.move_to(12);
        pick(&mut e, &skill);
        assert_eq!(shown(&e), "use the dumbify skill");
        assert_eq!(e.cursor(), 8 + skill.token.len() + 1);

        // `/foo` typed by hand stays plain text and goes as typed, even when
        // a picked skill of that name is around.
        let mut e = Editor::prompt();
        e.insert("try /foo and /dumbify");
        assert!(e.tokens().is_empty());
        let (sent, extra) = Kkode::expand_mentions(vec![skill], &e.text, std::path::Path::new("/w"));
        assert_eq!(sent, "try /foo and /dumbify");
        assert!(extra.is_empty());
    }

    /// A pasted image is a token at the caret showing its name; it is sent
    /// as `[name]` with its image while the token is there, and numbers keep
    /// counting up.
    #[test]
    fn pasted_image_tokens_carry_their_images() {
        let mut mentions: Vec<Mention> = Vec::new();
        let paste = |e: &mut Editor, mentions: &mut Vec<Mention>| {
            let m = image(&pasted_image_name(mentions, "png"));
            let (start, end) = e.selection_range();
            e.insert_word(start..end, &m.token);
            mentions.push(m);
        };
        let mut e = Editor::prompt();
        e.insert("look at please");
        e.move_to(7);
        paste(&mut e, &mut mentions);
        e.doc_end(false);
        e.insert(" and");
        paste(&mut e, &mut mentions);
        assert_eq!(shown(&e), "look at Pasted image 1.png please and Pasted image 2.png ");

        // One backspace after a token removes it, and its image with it.
        let first = e.tokens()[0].clone();
        e.move_to(first.end);
        e.backspace(Unit::Char);
        assert_eq!(shown(&e), "look at  please and Pasted image 2.png ");
        assert_eq!(pasted_image_name(&mentions, "png"), "Pasted image 3.png");
        let (sent, extra) = Kkode::expand_mentions(mentions.clone(), &e.text, std::path::Path::new("/w"));
        assert_eq!(sent, "look at  please and [Pasted image 2.png] ");
        assert_eq!(extra.iter().map(Attachment::name).collect::<Vec<_>>(), ["Pasted image 2.png"]);

        // Undo brings back the token and its image.
        e.undo();
        let (sent, extra) = Kkode::expand_mentions(mentions, &e.text, std::path::Path::new("/w"));
        assert_eq!(sent, "look at [Pasted image 1.png] please and [Pasted image 2.png] ");
        assert_eq!(extra.len(), 2);
    }

    /// Skills and images sit in the user's words in order, and go to the
    /// agent in that order; copying the prompt writes them out the same way.
    #[test]
    fn sent_text_keeps_word_order() {
        let skill = Mention::command(Kind::Skill, "dumbify", Some("Be simple.".into()));
        let pasted = image("Pasted image 1.png");
        let mut e = Editor::prompt();
        e.insert("hello so lets use /dumb");
        let (_, range) = compose::token_at(&e.text, e.cursor()).unwrap();
        e.insert_word(range, &skill.token);
        e.insert("and ");
        let (start, end) = e.selection_range();
        e.insert_word(start..end, &pasted.token);
        assert_eq!(shown(&e), "hello so lets use dumbify and Pasted image 1.png ");

        let mentions = vec![skill, pasted];
        assert_eq!(plain_prompt(&mentions, &e.text), "hello so lets use /dumbify and [Pasted image 1.png] ");
        let (sent, extra) = Kkode::expand_mentions(mentions, e.text.trim(), std::path::Path::new("/w"));
        assert_eq!(sent, "hello so lets use /dumbify and [Pasted image 1.png]");
        assert_eq!(extra.iter().map(Attachment::name).collect::<Vec<_>>(), ["Skill \"dumbify\"", "Pasted image 1.png"]);
    }
}
