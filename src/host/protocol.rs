//! One JSON message per line on the host's sockets.

use std::io::{self, BufRead, Read, Write};

use serde_json::Value;

const MAX_LINE: u64 = 8 * 1024 * 1024;

pub(crate) fn read_line(reader: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    reader.take(MAX_LINE + 1).read_until(b'\n', &mut line)?;
    if line.len() as u64 > MAX_LINE {
        return Err(io::Error::other("kkode Host message too large"));
    }
    Ok((!line.is_empty()).then_some(line))
}

pub(crate) fn write_line(writer: &mut impl Write, value: &Value) -> io::Result<()> {
    let encoded = serde_json::to_vec(value)?;
    if encoded.len() as u64 >= MAX_LINE {
        return Err(io::Error::other("kkode Host message too large"));
    }
    writer.write_all(&encoded)?;
    writer.write_all(b"\n")?;
    writer.flush()
}
