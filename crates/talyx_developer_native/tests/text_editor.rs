use serde_json::json;
use talyx_developer_native::{
    AssistAnswer, EditorKey, Position, Suggestion, SuggestionKind, TextEditor, TextEditorEvent,
    TextEditorProps, char_index_for_position, utf16_offset,
};

fn props(value: &str) -> TextEditorProps {
    serde_json::from_value(json!({"value":value,"language":"python","assist":true,"lineNumbers":true,"autoHeight":true,"keys":["Ctrl+S","Shift+Enter"]})).unwrap()
}

#[test]
fn owner_echo_does_not_overwrite_current_typing() {
    let mut v = TextEditor::new("cell".into(), props("one\r\ntwo")).unwrap();
    assert_eq!(v.value(), "one\ntwo");
    v.edit("first".into()).unwrap();
    v.edit("second".into()).unwrap();
    assert_eq!(
        v.take_events(),
        vec![
            TextEditorEvent::Changed {
                value: "first".into()
            },
            TextEditorEvent::Changed {
                value: "second".into()
            }
        ]
    );
    v.update(props("first"), 1).unwrap();
    assert_eq!(v.value(), "second");
    v.update(props("second"), 2).unwrap();
    v.update(props("owner newer"), 3).unwrap();
    assert_eq!(v.value(), "owner newer");
    let mut readonly = props("owner newer");
    readonly.read_only = true;
    v.update(readonly, 4).unwrap();
    assert!(v.edit("blocked".into()).is_err());
    assert!(!v.key(EditorKey::Escape));
    assert!(v.key(EditorKey::CtrlS));
    v.focus(true);
    v.focus(true);
    v.focus(false);
    assert_eq!(
        v.take_events(),
        vec![
            TextEditorEvent::Key {
                key: EditorKey::CtrlS
            },
            TextEditorEvent::Focus { focused: true },
            TextEditorEvent::Focus { focused: false }
        ]
    );
}
fn answer(id: &str, start: usize, end: usize) -> AssistAnswer {
    AssistAnswer::Complete {
        request_id: id.into(),
        start,
        end,
        items: vec![Suggestion {
            label: "变量".into(),
            kind: Some(SuggestionKind::Variable),
            detail: Some("local fixture".into()),
        }],
    }
}
#[test]
fn unicode_assist_offsets_and_exact_response() {
    let mut v = TextEditor::new("cell".into(), props("🐉.x")).unwrap();
    assert_eq!(utf16_offset(v.value(), 3), Some(4));
    assert_eq!(utf16_offset(v.value(), 4), None);
    let id = v.ask_complete(3, 0).unwrap();
    assert_eq!(
        v.take_events(),
        vec![TextEditorEvent::Complete {
            request_id: id.clone(),
            value: "🐉.x".into(),
            offset: 4
        }]
    );
    let mut p = props("🐉.x");
    p.answer = Some(answer("foreign", 3, 4));
    v.update(p, 20).unwrap();
    assert!(v.suggestions().is_empty());
    let mut p = props("🐉.x");
    p.answer = Some(answer(&id, 3, 4));
    v.update(p, 30).unwrap();
    assert_eq!(v.suggestions()[0].label, "变量");
    v.choose(0).unwrap();
    assert_eq!(v.value(), "🐉.变量");
    assert_eq!(
        v.take_events(),
        vec![TextEditorEvent::Changed {
            value: "🐉.变量".into()
        }]
    );
}
#[test]
fn stale_and_split_surrogate_assistance_are_ignored() {
    let mut v = TextEditor::new("cell".into(), props("🐉x")).unwrap();
    let id = v.ask_complete(1, 0).unwrap();
    let mut p = props("🐉x");
    p.answer = Some(answer(&id, 1, 2));
    v.update(p, 1).unwrap();
    assert!(v.suggestions().is_empty());
    let id = v.ask_complete(2, 10).unwrap();
    v.edit("newer".into()).unwrap();
    let mut p = props("newer");
    p.answer = Some(answer(&id, 0, 3));
    v.update(p, 11).unwrap();
    assert!(v.suggestions().is_empty());
    let id = v.ask_complete(3, 15).unwrap();
    let mut p = props("newer");
    p.answer = Some(answer(&id, 0, 3));
    v.update(p, 4015).unwrap();
    assert!(v.suggestions().is_empty());
    let id = v.ask_inspect(2, 4016).unwrap();
    let mut p = props("newer");
    p.answer = Some(AssistAnswer::Inspect {
        request_id: id,
        text: Some("fixture inspection".into()),
    });
    v.update(p, 4017).unwrap();
    assert_eq!(v.inspection(), Some("fixture inspection"));
}
#[test]
fn exact_line_positions_clamp_without_surrogate_splitting() {
    let value = "ab\n🐉x\n";
    assert_eq!(
        char_index_for_position(
            value,
            &Position {
                line: 2,
                column: Some(1)
            }
        ),
        3
    );
    assert_eq!(
        char_index_for_position(
            value,
            &Position {
                line: 2,
                column: Some(2)
            }
        ),
        3
    );
    assert_eq!(
        char_index_for_position(
            value,
            &Position {
                line: 2,
                column: Some(3)
            }
        ),
        4
    );
    assert_eq!(
        char_index_for_position(
            value,
            &Position {
                line: 99,
                column: None
            }
        ),
        value.chars().count()
    );
}
#[test]
fn native_controlled_editor_paints() {
    let mut v = TextEditor::new("cell".into(), props("let x = 1;\nprint(x)")).unwrap();
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(780., 480.),
            )),
            ..Default::default()
        },
        |ui| {
            egui::CentralPanel::default().show(ui, |ui| v.ui(ui));
        },
    );
    assert!(out.shapes.len() > 5);
    assert!(!ctx.tessellate(out.shapes, out.pixels_per_point).is_empty());
    out.textures_delta.clear();
}
