//! Bounded input and output.
//!
//! Every reader enforces explicit limits so a malformed or hostile input
//! fails with a clear error instead of exhausting memory. Traces can be read
//! from a single JSON document or streamed from JSON Lines.
//!
//! # JSON Lines trace format
//!
//! One JSON object per line, each with a `record` field:
//!
//! ```text
//! {"record":"header", "trace": { …an ExecutionTrace with "runs": [] … }}
//! {"record":"run",    "run":   { …a Run with "events": [] … }}
//! {"record":"event",  "run": 0, "event": { …an Event … }}
//! ```
//!
//! The header comes first. Each event names the run it belongs to, which
//! must already have appeared. Blank lines are ignored.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::trace::{Event, Run, Trace};
use crate::{Error, Result};

/// Explicit limits on inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Largest file read whole (JSON and YAML documents).
    pub max_document_bytes: u64,
    /// Largest JSON Lines file.
    pub max_stream_bytes: u64,
    /// Longest single JSON Lines record.
    pub max_line_bytes: usize,
    /// Most runs in one trace.
    pub max_runs: usize,
    /// Most events in one run.
    pub max_events_per_run: usize,
    /// Most events in one trace, across all runs.
    pub max_total_events: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_document_bytes: 256 * 1024 * 1024,
            max_stream_bytes: 4 * 1024 * 1024 * 1024,
            max_line_bytes: 16 * 1024 * 1024,
            max_runs: 10_000,
            max_events_per_run: 1_000_000,
            max_total_events: 20_000_000,
        }
    }
}

impl Limits {
    /// Checks a trace's shape against the run and event limits.
    pub fn check_trace(&self, trace: &Trace, context: &str) -> Result<()> {
        if trace.runs.len() > self.max_runs {
            return Err(Error::LimitExceeded {
                what: format!("{context}: {} runs", trace.runs.len()),
                limit: format!("{} runs", self.max_runs),
                hint: "split the trace, or raise the limit with --max-runs".into(),
            });
        }
        let total = trace.event_count() as u64;
        if total > self.max_total_events {
            return Err(Error::LimitExceeded {
                what: format!("{context}: {total} events"),
                limit: format!("{} events in total", self.max_total_events),
                hint: "split the trace, or raise the limit with --max-total-events".into(),
            });
        }
        for r in &trace.runs {
            if r.events.len() > self.max_events_per_run {
                return Err(Error::LimitExceeded {
                    what: format!("{context}: run {} has {} events", r.index, r.events.len()),
                    limit: format!("{} events per run", self.max_events_per_run),
                    hint: "raise the limit with --max-events-per-run".into(),
                });
            }
        }
        Ok(())
    }
}

/// Input formats, chosen by file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    JsonLines,
    Yaml,
}

impl Format {
    /// The format implied by a path's extension.
    pub fn from_path(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "json" => Some(Format::Json),
            "jsonl" | "ndjson" => Some(Format::JsonLines),
            "yaml" | "yml" => Some(Format::Yaml),
            _ => None,
        }
    }
}

fn open(path: &Path) -> Result<File> {
    File::open(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        action: "cannot read",
        source,
    })
}

fn file_len(path: &Path, f: &File) -> Result<u64> {
    f.metadata().map(|m| m.len()).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        action: "cannot read",
        source,
    })
}

/// Reads a whole file as UTF-8, refusing anything over `max` bytes.
pub fn read_limited(path: &Path, max: u64) -> Result<String> {
    let f = open(path)?;
    let len = file_len(path, &f)?;
    if len > max {
        return Err(Error::LimitExceeded {
            what: format!("{}: {len} bytes", path.display()),
            limit: format!("{max} bytes"),
            hint: "use JSON Lines for large traces, or raise the limit with --max-input-bytes"
                .into(),
        });
    }
    let mut buf = Vec::with_capacity(usize::try_from(len).unwrap_or(0));
    // Read one byte past the limit so a file that grows while being read
    // is still caught.
    f.take(max.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|source| Error::Io {
            path: path.to_path_buf(),
            action: "cannot read",
            source,
        })?;
    if buf.len() as u64 > max {
        return Err(Error::LimitExceeded {
            what: format!("{}: more than {max} bytes", path.display()),
            limit: format!("{max} bytes"),
            hint: "raise the limit with --max-input-bytes".into(),
        });
    }
    String::from_utf8(buf).map_err(|e| {
        Error::parse(
            path.display().to_string(),
            format!("not valid UTF-8 at byte {}", e.utf8_error().valid_up_to()),
        )
    })
}

/// Parses YAML into `T`, rejecting unknown fields where `T` does.
pub fn parse_yaml<T: DeserializeOwned>(text: &str, context: &str) -> Result<T> {
    serde_yaml_ng::from_str(text).map_err(|e| Error::Parse {
        context: context.to_string(),
        message: e.to_string(),
        hint: Some(yaml_hint(&e.to_string())),
    })
}

fn yaml_hint(message: &str) -> String {
    if message.contains("unknown field") {
        "remove or correct the field; `ballast validate` lists the fields each document accepts, and the JSON Schemas in schemas/ give editor completion".into()
    } else if message.contains("missing field") {
        "add the missing field; see the example produced by `ballast init`".into()
    } else {
        "check the YAML syntax and the field types".into()
    }
}

/// Parses JSON into `T`.
pub fn parse_json<T: DeserializeOwned>(text: &str, context: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|e| Error::Parse {
        context: context.to_string(),
        message: e.to_string(),
        hint: Some(if e.to_string().contains("unknown field") {
            "remove or correct the field; see schemas/ for the accepted fields".into()
        } else {
            "check that the file is a document written by this version of Ballast".into()
        }),
    })
}

/// Reads and parses a YAML document.
pub fn load_yaml<T: DeserializeOwned>(path: &Path, limits: &Limits) -> Result<T> {
    let text = read_limited(path, limits.max_document_bytes)?;
    parse_yaml(&text, &path.display().to_string())
}

/// Reads and parses a JSON document.
pub fn load_json<T: DeserializeOwned>(path: &Path, limits: &Limits) -> Result<T> {
    let text = read_limited(path, limits.max_document_bytes)?;
    parse_json(&text, &path.display().to_string())
}

/// One JSON Lines record.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "camelCase", deny_unknown_fields)]
enum Record {
    Header { trace: Box<Trace> },
    Run { run: Box<Run> },
    Event { run: u32, event: Box<Event> },
}

/// Reads a trace from a `.json` or `.jsonl` file and validates it.
pub fn read_trace(path: &Path, limits: &Limits) -> Result<Trace> {
    let ctx = path.display().to_string();
    let trace = match Format::from_path(path) {
        Some(Format::JsonLines) => {
            let f = open(path)?;
            let len = file_len(path, &f)?;
            if len > limits.max_stream_bytes {
                return Err(Error::LimitExceeded {
                    what: format!("{ctx}: {len} bytes"),
                    limit: format!("{} bytes", limits.max_stream_bytes),
                    hint: "raise the limit with --max-input-bytes".into(),
                });
            }
            read_trace_jsonl(BufReader::new(f), &ctx, limits)?
        }
        Some(Format::Json) | None => load_json::<Trace>(path, limits)?,
        Some(Format::Yaml) => {
            return Err(Error::invalid(
                &ctx,
                "traces are JSON or JSON Lines, not YAML",
                "pass a .json or .jsonl file written by `ballast record`",
            ));
        }
    };
    limits.check_trace(&trace, &ctx)?;
    trace.validate(&ctx)?;
    Ok(trace)
}

/// Streams a JSON Lines trace, holding one line at a time in addition to
/// the trace being built.
pub fn read_trace_jsonl<R: BufRead>(
    mut reader: R,
    context: &str,
    limits: &Limits,
) -> Result<Trace> {
    let mut trace: Option<Trace> = None;
    let mut line = Vec::new();
    let mut lineno = 0usize;
    let mut total_events = 0u64;
    loop {
        line.clear();
        lineno += 1;
        let n = (&mut reader)
            .take(limits.max_line_bytes as u64 + 1)
            .read_until(b'\n', &mut line)
            .map_err(|e| Error::parse(format!("{context}:{lineno}"), e.to_string()))?;
        if n == 0 {
            break;
        }
        if line.len() > limits.max_line_bytes {
            return Err(Error::LimitExceeded {
                what: format!("{context}:{lineno}: record"),
                limit: format!("{} bytes", limits.max_line_bytes),
                hint: "split large events across records; each JSON Lines record must stay under the limit".into(),
            });
        }
        let text = std::str::from_utf8(&line)
            .map_err(|_| Error::parse(format!("{context}:{lineno}"), "not valid UTF-8"))?
            .trim();
        if text.is_empty() {
            continue;
        }
        let rec: Record = parse_json(text, &format!("{context}:{lineno}"))?;
        match (rec, trace.as_mut()) {
            (Record::Header { trace: t }, None) => {
                if !t.runs.is_empty() {
                    return Err(Error::invalid(
                        format!("{context}:{lineno}"),
                        "the header's trace has runs",
                        "put runs in their own `run` records",
                    ));
                }
                trace = Some(*t);
            }
            (Record::Header { .. }, Some(_)) => {
                return Err(Error::invalid(
                    format!("{context}:{lineno}"),
                    "a second header record",
                    "a JSON Lines trace has exactly one header, on the first line",
                ));
            }
            (_, None) => {
                return Err(Error::invalid(
                    format!("{context}:{lineno}"),
                    "a record before the header",
                    "the first record must be {\"record\":\"header\", …}",
                ));
            }
            (Record::Run { run }, Some(t)) => {
                if !run.events.is_empty() {
                    return Err(Error::invalid(
                        format!("{context}:{lineno}"),
                        "a run record with inline events",
                        "put events in their own `event` records",
                    ));
                }
                if t.runs.len() >= limits.max_runs {
                    return Err(Error::LimitExceeded {
                        what: format!("{context}: runs"),
                        limit: format!("{} runs", limits.max_runs),
                        hint: "raise the limit with --max-runs".into(),
                    });
                }
                t.runs.push(*run);
            }
            (Record::Event { run, event }, Some(t)) => {
                let Some(r) = t.runs.iter_mut().find(|r| r.index == run) else {
                    return Err(Error::invalid(
                        format!("{context}:{lineno}"),
                        format!("an event for run {run}, which has no run record"),
                        "write each run record before its events",
                    ));
                };
                if r.events.len() >= limits.max_events_per_run {
                    return Err(Error::LimitExceeded {
                        what: format!("{context}: run {run} events"),
                        limit: format!("{} events per run", limits.max_events_per_run),
                        hint: "raise the limit with --max-events-per-run".into(),
                    });
                }
                total_events += 1;
                if total_events > limits.max_total_events {
                    return Err(Error::LimitExceeded {
                        what: format!("{context}: events"),
                        limit: format!("{} events in total", limits.max_total_events),
                        hint: "split the trace, or raise the limit with --max-total-events".into(),
                    });
                }
                r.events.push(*event);
            }
        }
    }
    trace.ok_or_else(|| {
        Error::invalid(
            context,
            "the file holds no header record",
            "write traces with `ballast record --output trace.jsonl`",
        )
    })
}

/// Writes a trace as JSON Lines.
pub fn write_trace_jsonl<W: Write>(trace: &Trace, mut w: W) -> std::io::Result<()> {
    let mut header = trace.clone();
    header.runs.clear();
    write_line(
        &mut w,
        &Record::Header {
            trace: Box::new(header),
        },
    )?;
    for run in &trace.runs {
        let mut r = run.clone();
        r.events.clear();
        write_line(&mut w, &Record::Run { run: Box::new(r) })?;
        for ev in &run.events {
            write_line(
                &mut w,
                &Record::Event {
                    run: run.index,
                    event: Box::new(ev.clone()),
                },
            )?;
        }
    }
    w.flush()
}

fn write_line<W: Write>(w: &mut W, rec: &Record) -> std::io::Result<()> {
    serde_json::to_writer(&mut *w, rec)?;
    w.write_all(b"\n")
}

/// Serialises a value as pretty JSON with a trailing newline.
pub fn to_json_pretty<T: Serialize>(value: &T) -> Result<String> {
    let mut s = serde_json::to_string_pretty(value)
        .map_err(|e| Error::Execution(format!("cannot serialise output: {e}")))?;
    s.push('\n');
    Ok(s)
}

/// Writes text to a file, creating or replacing it.
pub fn write_file(path: &Path, contents: &[u8]) -> Result<()> {
    std::fs::write(path, contents).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        action: "cannot write",
        source,
    })
}

/// Writes a trace to a path, as JSON Lines when the extension is `.jsonl`
/// and as pretty JSON otherwise.
pub fn write_trace(path: &Path, trace: &Trace) -> Result<()> {
    let io_err = |source| Error::Io {
        path: path.to_path_buf(),
        action: "cannot write",
        source,
    };
    match Format::from_path(path) {
        Some(Format::JsonLines) => {
            let f = File::create(path).map_err(io_err)?;
            write_trace_jsonl(trace, std::io::BufWriter::new(f)).map_err(io_err)
        }
        _ => write_file(path, to_json_pretty(trace)?.as_bytes()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::{CallStatus, ModelCall, TokenUsage};

    fn sample() -> Trace {
        let mut t: Trace = crate::trace::tests_support::minimal();
        t.runs[0].events.push(Event::ModelCall(ModelCall {
            seq: 0,
            start_ms: 0,
            duration_ms: 5,
            provider: "p".into(),
            model: "m".into(),
            usage: TokenUsage {
                input_tokens: 10,
                output_tokens: 2,
                cached_input_tokens: 0,
            },
            status: CallStatus::Success,
            attempt: 1,
            retry_of: None,
            request_hash: None,
            destination: None,
            basis: crate::evidence::Basis::Simulated,
        }));
        t
    }

    #[test]
    fn jsonl_round_trip() {
        let t = sample();
        let mut buf = Vec::new();
        assert!(write_trace_jsonl(&t, &mut buf).is_ok());
        let back = read_trace_jsonl(&buf[..], "mem", &Limits::default());
        assert_eq!(back.ok(), Some(t));
    }

    #[test]
    fn jsonl_rejects_event_before_run() {
        let t = sample();
        let mut buf = Vec::new();
        assert!(write_trace_jsonl(&t, &mut buf).is_ok());
        let text = String::from_utf8(buf).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let bad = format!("{}\n{}\n", lines[0], lines[2]);
        assert!(read_trace_jsonl(bad.as_bytes(), "mem", &Limits::default()).is_err());
    }

    #[test]
    fn jsonl_enforces_line_limit() {
        let t = sample();
        let mut buf = Vec::new();
        assert!(write_trace_jsonl(&t, &mut buf).is_ok());
        let limits = Limits {
            max_line_bytes: 64,
            ..Limits::default()
        };
        let err = read_trace_jsonl(&buf[..], "mem", &limits);
        assert!(matches!(err, Err(Error::LimitExceeded { .. })));
    }

    #[test]
    fn jsonl_enforces_event_limit() {
        let t = sample();
        let mut buf = Vec::new();
        assert!(write_trace_jsonl(&t, &mut buf).is_ok());
        let limits = Limits {
            max_events_per_run: 0,
            ..Limits::default()
        };
        assert!(read_trace_jsonl(&buf[..], "mem", &limits).is_err());
    }

    #[test]
    fn garbage_is_a_parse_error() {
        let r = read_trace_jsonl(&b"not json\n"[..], "mem", &Limits::default());
        assert!(matches!(r, Err(Error::Parse { .. })));
        let r = read_trace_jsonl(&b""[..], "mem", &Limits::default());
        assert!(r.is_err());
    }

    #[test]
    fn document_limit_is_enforced() {
        let dir = tempfile::tempdir();
        let Ok(dir) = dir else { return };
        let p = dir.path().join("big.json");
        assert!(std::fs::write(&p, vec![b' '; 100]).is_ok());
        assert!(matches!(
            read_limited(&p, 10),
            Err(Error::LimitExceeded { .. })
        ));
        assert!(read_limited(&p, 100).is_ok());
    }
}
