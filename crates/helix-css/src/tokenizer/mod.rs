//! CSS Syntax Level 3 tokenization module.

pub mod escape;
pub mod token;
#[allow(clippy::module_inception)]
pub mod tokenizer;

pub use token::{Token, TokenKind};
pub use tokenizer::Tokenizer;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::CssLimits;

    fn kinds(css: &str) -> Vec<TokenKind> {
        Tokenizer::new(css)
            .tokenize_all()
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    #[test]
    fn tokenizes_basic_rule_and_delimiters() {
        let toks = kinds("div#main.card > p { color: #38bdf8; margin: 10px 50%; }");
        assert_eq!(
            toks,
            vec![
                TokenKind::Ident("div".into()),
                TokenKind::Hash {
                    value: "main".into(),
                    is_id: true
                },
                TokenKind::Delim('.'),
                TokenKind::Ident("card".into()),
                TokenKind::Whitespace,
                TokenKind::Delim('>'),
                TokenKind::Whitespace,
                TokenKind::Ident("p".into()),
                TokenKind::Whitespace,
                TokenKind::LeftCurly,
                TokenKind::Whitespace,
                TokenKind::Ident("color".into()),
                TokenKind::Colon,
                TokenKind::Whitespace,
                TokenKind::Hash {
                    value: "38bdf8".into(),
                    is_id: false
                },
                TokenKind::Semicolon,
                TokenKind::Whitespace,
                TokenKind::Ident("margin".into()),
                TokenKind::Colon,
                TokenKind::Whitespace,
                TokenKind::Dimension {
                    value: 10.0,
                    int_value: Some(10),
                    unit: "px".into()
                },
                TokenKind::Whitespace,
                TokenKind::Percentage {
                    value: 50.0,
                    int_value: Some(50)
                },
                TokenKind::Semicolon,
                TokenKind::Whitespace,
                TokenKind::RightCurly,
            ]
        );
    }

    #[test]
    fn tokenizes_cdo_cdc_at_keywords_and_numbers() {
        let toks = kinds("<!-- @media --> +1.5e2 -3 .25");
        assert_eq!(
            toks,
            vec![
                TokenKind::Cdo,
                TokenKind::Whitespace,
                TokenKind::AtKeyword("media".into()),
                TokenKind::Whitespace,
                TokenKind::Cdc,
                TokenKind::Whitespace,
                TokenKind::Number {
                    value: 150.0,
                    int_value: None,
                    has_sign: true
                },
                TokenKind::Whitespace,
                TokenKind::Number {
                    value: -3.0,
                    int_value: Some(-3),
                    has_sign: true
                },
                TokenKind::Whitespace,
                TokenKind::Number {
                    value: 0.25,
                    int_value: None,
                    has_sign: false
                },
            ]
        );
    }

    #[test]
    fn handles_unicode_escapes_and_null_surrogate_replacement() {
        assert_eq!(kinds("\\61 b"), vec![TokenKind::Ident("ab".into())]);
        assert_eq!(kinds("\\0"), vec![TokenKind::Ident("\u{FFFD}".into())]);
        assert_eq!(kinds("\\D800"), vec![TokenKind::Ident("\u{FFFD}".into())]);
        assert_eq!(kinds("\\110000"), vec![TokenKind::Ident("\u{FFFD}".into())]);
        assert_eq!(kinds("\\2605"), vec![TokenKind::Ident("\u{2605}".into())]);
        // Raw null byte is preprocessed to U+FFFD
        assert_eq!(kinds("\0"), vec![TokenKind::Ident("\u{FFFD}".into())]);
    }

    #[test]
    fn handles_strings_bad_strings_urls_and_bad_urls() {
        assert_eq!(
            kinds("\"hello\\\nworld\""),
            vec![TokenKind::String("helloworld".into())]
        );
        let mut t = Tokenizer::new("\"bad\nstring\"");
        let out = t.tokenize_all();
        assert_eq!(out[0].kind, TokenKind::BadString);
        assert!(t.diagnostics().has_errors());

        assert_eq!(
            kinds("url(  https://helix.invalid/a.css  )"),
            vec![TokenKind::Url("https://helix.invalid/a.css".into())]
        );
        assert_eq!(
            kinds("url(\"quoted.css\")"),
            vec![
                TokenKind::Function("url".into()),
                TokenKind::String("quoted.css".into()),
                TokenKind::RightParen
            ]
        );
        assert_eq!(kinds("url(bad ( paren)"), vec![TokenKind::BadUrl]);
    }

    #[test]
    fn handles_comments_and_unclosed_comment_diagnostic() {
        assert_eq!(
            kinds("a/* ignore */b"),
            vec![TokenKind::Ident("a".into()), TokenKind::Ident("b".into())]
        );
        let mut t = Tokenizer::new("a /* unclosed");
        let out = t.tokenize_all();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].kind, TokenKind::Ident("a".into()));
        assert_eq!(out[1].kind, TokenKind::Whitespace);
        assert!(t.diagnostics().has_errors());
    }

    #[test]
    fn enforces_max_tokens_and_max_bytes() {
        let limits = CssLimits {
            max_tokens: 3,
            ..CssLimits::default()
        };
        let mut t = Tokenizer::with_limits("a b c d", limits);
        let toks = t.tokenize_all();
        assert_eq!(toks.len(), 3);
        assert!(t.aborted().is_some());

        let byte_limits = CssLimits {
            max_stylesheet_bytes: 2,
            ..CssLimits::default()
        };
        let mut t2 = Tokenizer::with_limits("a b", byte_limits);
        assert_eq!(t2.tokenize_all(), []);
        assert!(t2.aborted().is_some());
    }
}
