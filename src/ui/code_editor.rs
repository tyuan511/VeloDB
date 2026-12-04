use crate::ui::syntax_highlighter::fast_highlighter_factory;
use crate::ui::theme::VeloTheme;
use gpui::{div, prelude::*, px, AnyElement, App, Context, Entity, Hsla, Pixels, Window};
use gpui_component::input::{Editor, EditorState};
use serde_json::Value;

/// Options for constructing a shared code/JSON `EditorState`.
pub struct CodeEditorOptions {
    pub language: &'static str,
    pub show_line_numbers: bool,
    pub folding: bool,
    pub soft_wrap: bool,
    pub searchable: bool,
    pub placeholder: Option<&'static str>,
    pub default_value: Option<String>,
}

impl CodeEditorOptions {
    /// Standard JSON / smart-JSON editor configuration shared across
    /// Inspector, Redis key detail, Redis modal, etc.
    pub fn json(show_line_numbers: bool) -> Self {
        Self {
            language: "json",
            show_line_numbers,
            folding: true,
            soft_wrap: true,
            searchable: true,
            placeholder: None,
            default_value: None,
        }
    }

    pub fn language(mut self, language: &'static str) -> Self {
        self.language = language;
        self
    }

    pub fn folding(mut self, folding: bool) -> Self {
        self.folding = folding;
        self
    }

    pub fn soft_wrap(mut self, soft_wrap: bool) -> Self {
        self.soft_wrap = soft_wrap;
        self
    }

    #[allow(dead_code)]
    pub fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    pub fn placeholder(mut self, placeholder: &'static str) -> Self {
        self.placeholder = Some(placeholder);
        self
    }

    pub fn default_value(mut self, value: impl Into<String>) -> Self {
        self.default_value = Some(value.into());
        self
    }
}

/// Build a configured `EditorState` using shared defaults.
pub fn build_code_editor_state(
    options: CodeEditorOptions,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) -> EditorState {
    let mut state = EditorState::new(window, cx)
        .language(options.language)
        .line_number(options.show_line_numbers)
        .folding(options.folding)
        .soft_wrap(options.soft_wrap)
        .searchable(options.searchable);
    state.set_highlighter_factory(fast_highlighter_factory(), cx);
    if let Some(placeholder) = options.placeholder {
        state = state.placeholder(placeholder);
    }
    if let Some(value) = options.default_value {
        state = state.default_value(value);
    }
    state
}

/// Create a shared `Entity<EditorState>` with the given options.
pub fn new_code_editor_state(
    options: CodeEditorOptions,
    window: &mut Window,
    cx: &mut App,
) -> Entity<EditorState> {
    cx.new(|cx| build_code_editor_state(options, window, cx))
}

/// Whether raw text looks like a JSON object or array.
pub fn looks_like_json(raw: &str) -> bool {
    let trimmed = raw.trim_start();
    trimmed.starts_with('{') || trimmed.starts_with('[')
}

/// Structured JSON validation error location & message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonDiagnostic {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

/// Apply `"json"` vs `"text"` highlighter and optional JSON error diagnostic to an `EditorState`.
pub fn apply_json_editor_state(
    ed: &mut EditorState,
    use_json_highlight: bool,
    diagnostic: Option<&JsonDiagnostic>,
    cx: &mut Context<EditorState>,
) {
    let language = if use_json_highlight { "json" } else { "text" };
    if ed.language_name() != language {
        ed.set_highlighter(language, cx);
    }
    if let Some(diags) = ed.diagnostics_mut() {
        diags.clear();
        if let Some(err) = diagnostic {
            let line = err.line.saturating_sub(1) as u32;
            let col = err.col.saturating_sub(1) as u32;
            diags.push(lsp_types::Diagnostic {
                range: lsp_types::Range::new(
                    lsp_types::Position::new(line, col),
                    lsp_types::Position::new(line, col.saturating_add(1)),
                ),
                severity: Some(lsp_types::DiagnosticSeverity::ERROR),
                source: Some("json".to_owned()),
                message: err.message.clone(),
                ..Default::default()
            });
        }
    }
}

/// Inspect an editor's current text and synchronize its JSON syntax highlighting
/// and inline error diagnostics.
///
/// - When `force_json` is true (e.g. Redis Hash/List/Set/ZSet or JSON column),
///   highlighting is always `"json"` and non-empty text is validated as JSON.
/// - When `force_json` is false (e.g. Redis String or plain text column),
///   highlighting switches to `"json"` automatically when the text starts with `{` or `[`.
pub fn sync_json_editor(
    editor: &Entity<EditorState>,
    force_json: bool,
    cx: &mut App,
) {
    let raw = editor.read(cx).text().to_string();
    let trimmed = raw.trim();
    let is_json = force_json || looks_like_json(trimmed);
    let diagnostic = if is_json && !trimmed.is_empty() {
        match serde_json::from_str::<Value>(&raw) {
            Ok(_) => None,
            Err(err) => Some(JsonDiagnostic {
                line: err.line(),
                col: err.column(),
                message: err.to_string(),
            }),
        }
    } else {
        None
    };

    editor.update(cx, |ed, cx| {
        apply_json_editor_state(ed, is_json, diagnostic.as_ref(), cx);
    });
}

/// Visual options for rendering a framed code/JSON editor box.
pub struct CodeEditorBoxOptions {
    pub bg: Hsla,
    pub border_color: Hsla,
    pub radius: Pixels,
    pub font_size: Option<Pixels>,
    pub readonly: bool,
    pub fixed_height: Option<Pixels>,
    pub min_height: Option<Pixels>,
}

impl CodeEditorBoxOptions {
    pub fn from_theme(t: &VeloTheme) -> Self {
        Self {
            bg: t.surface_1,
            border_color: t.border,
            radius: px(7.0),
            font_size: None,
            readonly: false,
            fixed_height: None,
            min_height: None,
        }
    }

    pub fn bg(mut self, bg: Hsla) -> Self {
        self.bg = bg;
        self
    }

    pub fn border_color(mut self, border_color: Hsla) -> Self {
        self.border_color = border_color;
        self
    }

    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }

    pub fn font_size(mut self, font_size: Pixels) -> Self {
        self.font_size = Some(font_size);
        self
    }

    pub fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    pub fn fixed_height(mut self, height: Pixels) -> Self {
        self.fixed_height = Some(height);
        self
    }

    pub fn min_height(mut self, height: Pixels) -> Self {
        self.min_height = Some(height);
        self
    }
}

/// Render a framed `Editor` with consistent border, background, and appearance settings.
pub fn render_code_editor_box(
    editor: &Entity<EditorState>,
    options: CodeEditorBoxOptions,
) -> AnyElement {
    let mut inner = Editor::new(editor)
        .appearance(false)
        .bordered(false)
        .readonly(options.readonly)
        .when_some(options.font_size, |ed, fs| ed.text_size(fs));

    let mut container = div()
        .rounded(options.radius)
        .bg(options.bg)
        .border_1()
        .border_color(options.border_color)
        .overflow_hidden()
        .flex()
        .flex_col();

    if let Some(h) = options.fixed_height {
        inner = inner.h(h);
        container = container.h(h);
    } else {
        inner = inner.h_full();
        container = container.flex_1().size_full();
        container = match options.min_height {
            Some(min_h) => container.min_h(min_h),
            None => container.min_h_0(),
        };
    }

    container.child(inner).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::looks_like_json;

    #[test]
    fn detects_json_object_and_array_prefixes() {
        assert!(looks_like_json("{\"a\": 1}"));
        assert!(looks_like_json("  \n\t [1, 2, 3]"));
        assert!(!looks_like_json("hello world"));
        assert!(!looks_like_json("12345"));
        assert!(!looks_like_json(""));
    }
}
