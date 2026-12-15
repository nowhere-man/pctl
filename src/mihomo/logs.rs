use anyhow::Result;
use regex::Regex;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

const LIMIT: u64 = 5 * 1024 * 1024;
const FILES: [&str; 3] = ["mihomo.log", "mihomo.log.1", "mihomo.log.2"];

pub fn capture(dir: &Path, mut input: impl io::BufRead) -> Result<()> {
    if let Err(err) = rotate(dir, &mut input) {
        // Keep the pipe open so a full disk cannot terminate Mihomo with SIGPIPE.
        eprintln!("pctl: cannot write Mihomo logs: {err}");
        io::copy(&mut input, &mut io::sink())?;
    }
    Ok(())
}

fn rotate(dir: &Path, input: &mut impl io::BufRead) -> Result<()> {
    let [current, previous, oldest] = FILES.map(|name| dir.join(name));
    loop {
        let mut file = File::options()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&current)?;
        let size = file.metadata()?.len();
        if size > LIMIT {
            // Migrate an unbounded log left by earlier releases.
            let mut old = File::open(&current)?;
            old.seek(SeekFrom::End(-(LIMIT as i64)))?;
            let mut tail = tempfile::NamedTempFile::new_in(dir)?;
            io::copy(&mut old, &mut tail)?;
            tail.persist(&current)?;
        } else {
            io::copy(&mut input.by_ref().take(LIMIT - size), &mut file)?;
        }
        if input.fill_buf()?.is_empty() {
            return Ok(());
        }
        if previous.exists() {
            fs::rename(&previous, &oldest)?;
        }
        fs::rename(&current, &previous)?;
    }
}

pub fn recent(dir: &Path) -> Result<String> {
    let mut chunks = Vec::new();
    let mut lines = 0;
    for name in FILES {
        let mut file = match File::open(dir.join(name)) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        file.seek(SeekFrom::Start(
            file.metadata()?.len().saturating_sub(LIMIT),
        ))?;
        let mut data = Vec::new();
        file.take(LIMIT).read_to_end(&mut data)?;
        lines += data.iter().filter(|&&b| b == b'\n').count();
        chunks.push(data);
        if lines > 100 {
            break;
        }
    }
    // Reassemble bytes before decoding and redacting a line split across files.
    chunks.reverse();
    let bytes = chunks.concat();
    let text = String::from_utf8_lossy(&bytes);
    let private =
        Regex::new(r"(?i)(https?://|token[=:]|password[=:]|secret[=:]|authorization:|://).*")?;
    let mut rows: Vec<_> = text
        .lines()
        .rev()
        .take(100)
        .map(|line| private.replace_all(line, "[redacted]"))
        .collect();
    rows.reverse();
    Ok(rows.join("\n"))
}

#[test]
fn rotates_while_writing_and_reads_across_boundaries() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut data = vec![b'X'; LIMIT as usize * 3];
    for chunk in data.chunks_mut(80) {
        chunk[79] = b'\n';
    }
    let end = data.len();
    data[end - 6..].copy_from_slice(b"token=");
    data.extend_from_slice(b"private\nlatest\n");
    capture(dir, &data[..]).unwrap();
    assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
    for file in FILES {
        assert!(dir.join(file).metadata().unwrap().len() <= LIMIT);
    }
    let text = recent(dir).unwrap();
    assert_eq!(text.lines().count(), 100);
    assert!(text.ends_with("[redacted]\nlatest") && !text.contains("private"));
}
