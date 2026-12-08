use sha2::{Digest, Sha256};

use crate::extraction::{
    extract_call_candidates, extract_comments, extract_extends_implements, extract_pou_end_lines,
    extract_variables_with_directions, mask_non_code, strip_comments, transform_source,
};

const TOKENS: &[&str] = &[
    "(",
    ")",
    "*",
    "/",
    "//",
    "(*",
    "*)",
    "{",
    "}",
    "{attribute",
    "{ ATTRIBUTE😀",
    "'",
    "\"",
    "$",
    "$'",
    "$\"",
    "$😀",
    "''",
    "\"\"",
    "\\",
    "\r",
    "\n",
    "\r\n",
    "\u{2028}",
    "\u{2029}",
    "\t",
    "\u{feff}",
    "\u{00a0}",
    "😀",
    "Ж",
    "\0",
    "Call()",
    "obj.Next()",
    "_skip()",
    "sin(x)",
    "DATE_AND_TIME_TO_LINT(t)",
    "name",
    "λTail()",
    "PROGRAM P\nVAR\n a,b:FB_T;\nEND_VAR\n",
    "END_PROGRAM\n",
    "FUNCTION_BLOCK P EXTENDS Base IMPLEMENTS IOne, ITwo\n",
    "END_FUNCTION_BLOCK\n",
    "VAR_INPUT\n a : ARRAY [0..2] OF POINTER TO FB_T;\nEND_VAR\n",
];

fn mixed_sources() -> Vec<String> {
    let mut sources = vec![String::new()];
    for left in TOKENS {
        sources.push((*left).to_owned());
        for right in TOKENS {
            sources.push(format!("{left}{right}"));
        }
    }
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for _ in 0..1_024 {
        let mut source = String::new();
        for _ in 0..96 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            source.push_str(TOKENS[((state >> 32) % TOKENS.len() as u64) as usize]);
        }
        sources.push(source);
    }
    sources
}

fn add_text(hash: &mut Sha256, text: &str) {
    hash.update((text.len() as u64).to_le_bytes());
    hash.update(text.as_bytes());
}

fn add_comments(hash: &mut Sha256, comments: &[String]) {
    hash.update((comments.len() as u64).to_le_bytes());
    for comment in comments {
        add_text(hash, comment);
    }
}

pub(super) fn corpus_digest() -> String {
    let mut hash = Sha256::new();
    for source in mixed_sources() {
        add_text(&mut hash, &source);
        for mask_strings in [false, true] {
            for keep_attributes in [false, true] {
                let result = transform_source(&source, mask_strings, keep_attributes);
                add_text(&mut hash, &result.text);
                add_comments(&mut hash, &result.comments);
            }
        }
        add_text(&mut hash, &mask_non_code(&source));
        add_text(&mut hash, &strip_comments(&source));
        add_comments(&mut hash, &extract_comments(&source));
        let calls = extract_call_candidates(&source);
        hash.update((calls.len() as u64).to_le_bytes());
        for call in calls {
            add_text(&mut hash, &call.callee_name);
            hash.update(call.line.to_le_bytes());
            hash.update(call.character.to_le_bytes());
        }
        add_text(
            &mut hash,
            &format!("{:?}", extract_variables_with_directions(&source)),
        );
        add_text(
            &mut hash,
            &format!("{:?}", extract_extends_implements(&source)),
        );
        add_text(&mut hash, &format!("{:?}", extract_pou_end_lines(&source)));
    }
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[test]
fn mixed_corpus_matches_native_3df5bd845e539e686307e9dd06feb7f8a051226e() {
    assert_eq!(
        corpus_digest(),
        "af66a9a7c6721cee838038d8b646675c39d35b208832c86b21d59554c3ff9a89"
    );
}

#[test]
fn masked_unicode_keeps_utf16_columns_and_crlf_across_st_escapes() {
    let source = "\u{feff}😀A(); '$😀''x$'y\r\nz'; B\u{00a0}();\rC();\n(* α(* β *)😀\r\nγ *)D();";
    let calls = extract_call_candidates(source);
    assert_eq!(
        calls
            .iter()
            .map(|call| (call.callee_name.as_str(), call.line, call.character))
            .collect::<Vec<_>>(),
        [("A", 1, 3), ("B", 2, 4), ("C", 2, 10), ("D", 4, 4)]
    );
    for mask_strings in [false, true] {
        for keep_attributes in [false, true] {
            let result = transform_source(source, mask_strings, keep_attributes);
            assert_eq!(
                result.text.encode_utf16().count(),
                source.encode_utf16().count()
            );
            let endings = |text: &str| {
                text.encode_utf16()
                    .enumerate()
                    .filter(|(_, unit)| matches!(*unit, 10 | 13))
                    .collect::<Vec<_>>()
            };
            assert_eq!(endings(&result.text), endings(source));
        }
    }
}
