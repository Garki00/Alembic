use crate::{Result, ToolError};
use std::io::{BufRead, BufReader, Read};

pub(super) const WHOLE: u64 = 256 * 1024;
pub(super) const TOKENS: usize = 25_000;
const LINE_BYTES: usize = WHOLE as usize;

fn read_error(_: std::io::Error) -> ToolError {
    ToolError::new("read_failed", "Could not read file data.")
}

pub(super) fn weight(ch: char) -> usize {
    if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
        2
    } else {
        1
    }
}

pub(super) fn prefix(text: &str, mut remaining: usize) -> &str {
    for (index, ch) in text.char_indices() {
        let Some(left) = remaining.checked_sub(weight(ch)) else {
            return &text[..index];
        };
        remaining = left;
    }
    text
}

pub(super) fn reader(file: impl Read) -> Result<BufReader<impl Read>> {
    let mut input = BufReader::new(file);
    if input.fill_buf().map_err(read_error)?.contains(&0) {
        return Err(ToolError::new(
            "binary_file",
            "Cannot read a binary file as text.",
        ));
    }
    Ok(input)
}

/// Yield one line at a time. Oversized rows are reported without retaining the full row.
pub(super) fn lines(
    mut input: impl BufRead,
    mut visit: impl FnMut(usize, Option<&str>) -> Result<bool>,
) -> Result<usize> {
    let mut row = Vec::new();
    let mut overflow = false;
    let mut number = 0;
    let mut skip_lf = false;
    loop {
        let buf = input.fill_buf().map_err(read_error)?;
        if buf.is_empty() {
            if overflow || !row.is_empty() {
                number += 1;
                let text = String::from_utf8_lossy(&row);
                visit(number, (!overflow).then_some(text.as_ref()))?;
            }
            return Ok(number);
        }
        if skip_lf {
            skip_lf = false;
            if buf[0] == b'\n' {
                input.consume(1);
                continue;
            }
        }
        let end = buf
            .iter()
            .position(|b| matches!(b, b'\n' | b'\r'))
            .unwrap_or(buf.len());
        // 只保留有界的单行缓冲，超长行仍然计数以保证后续 offset 正确。
        if !overflow && row.len() + end <= LINE_BYTES {
            row.extend_from_slice(&buf[..end])
        } else {
            overflow = true
        }
        if end == buf.len() {
            input.consume(end);
            continue;
        }
        skip_lf = buf[end] == b'\r';
        input.consume(end + 1);
        number += 1;
        let text = String::from_utf8_lossy(&row);
        if !visit(number, (!overflow).then_some(text.as_ref()))? {
            return Ok(number);
        }
        row.clear();
        overflow = false;
    }
}

#[test]
fn mixed_line_endings() {
    let input = BufReader::with_capacity(1, &b"a\r\nb\rc\n\n"[..]);
    let mut rows = Vec::new();
    assert_eq!(
        lines(input, |_, line| {
            rows.push(line.unwrap().to_owned());
            Ok(true)
        })
        .unwrap(),
        4
    );
    assert_eq!(rows, ["a", "b", "c", ""]);
}
