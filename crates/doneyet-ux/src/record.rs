use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::SystemTime;

use doneyet_core::event::DomainEvent;
use doneyet_core::model::{Outcome, RunsPage, World};
use doneyet_core::ports::{RenderResult, Renderer};
use serde::{Deserialize, Serialize};

pub const RECORD_VERSION: u8 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderRecord {
    pub v: u8,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts: Option<u64>,
    pub world: World,
    pub events: Vec<DomainEvent>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinishRecord {
    pub v: u8,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts: Option<u64>,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageRecord {
    pub v: u8,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts: Option<u64>,
    pub page: RunsPage,
}

pub fn write_page_line<W: Write>(out: &mut W, page: &RunsPage) -> std::io::Result<()> {
    let record = PageRecord {
        v: RECORD_VERSION,
        kind: "page".to_string(),
        ts: Some(now_epoch_millis()),
        page: page.clone(),
    };
    serde_json::to_writer(&mut *out, &record)?;
    writeln!(out)
}

pub struct TeeRenderer<W: Write> {
    primary: Box<dyn Renderer>,
    sink: Option<BufWriter<W>>,
}

impl TeeRenderer<File> {
    pub fn new(primary: Box<dyn Renderer>, path: &Path) -> std::io::Result<Self> {
        Ok(Self {
            primary,
            sink: Some(BufWriter::new(File::create(path)?)),
        })
    }
}

impl<W: Write> TeeRenderer<W> {
    pub fn with_writer(primary: Box<dyn Renderer>, writer: W) -> Self {
        Self {
            primary,
            sink: Some(BufWriter::new(writer)),
        }
    }

    fn write_line<S: Serialize>(&mut self, record: S) {
        write_json_line(&mut self.sink, &record)
    }
}

fn write_json_line<W: Write, S: Serialize>(sink: &mut Option<BufWriter<W>>, record: &S) {
    let Some(out) = sink.as_mut() else {
        return;
    };
    let written = serde_json::to_string(record)
        .map_err(std::io::Error::other)
        .and_then(|line| out.write_all(line.as_bytes()))
        .and_then(|()| out.write_all(b"\n"));
    if let Err(error) = written {
        tracing::warn!("recording disabled: {error}");
        *sink = None;
    }
}

impl<W: Write + Send> Renderer for TeeRenderer<W> {
    fn render(&mut self, world: &World, events: &[DomainEvent]) -> RenderResult<()> {
        self.primary.render(world, events)?;
        self.write_line(RenderRecord {
            v: RECORD_VERSION,
            kind: "render".to_string(),
            ts: Some(now_epoch_millis()),
            world: world.clone(),
            events: events.to_vec(),
        });
        Ok(())
    }

    fn finish(&mut self, outcome: &Outcome) -> RenderResult<()> {
        self.primary.finish(outcome)?;
        self.write_line(FinishRecord {
            v: RECORD_VERSION,
            kind: "finish".to_string(),
            ts: Some(now_epoch_millis()),
            outcome: outcome.clone(),
        });
        if let Some(sink) = self.sink.as_mut() {
            let _ = sink.flush();
        }
        Ok(())
    }
}

fn now_epoch_millis() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

pub struct JsonlRenderer<W: Write> {
    sink: Option<BufWriter<W>>,
}

impl<W: Write> JsonlRenderer<W> {
    pub fn new(writer: W) -> Self {
        Self {
            sink: Some(BufWriter::new(writer)),
        }
    }
}

impl<W: Write + Send> Renderer for JsonlRenderer<W> {
    fn render(&mut self, world: &World, events: &[DomainEvent]) -> RenderResult<()> {
        write_json_line(
            &mut self.sink,
            &RenderRecord {
                v: RECORD_VERSION,
                kind: "render".to_string(),
                ts: Some(now_epoch_millis()),
                world: world.clone(),
                events: events.to_vec(),
            },
        );
        Ok(())
    }

    fn finish(&mut self, outcome: &Outcome) -> RenderResult<()> {
        write_json_line(
            &mut self.sink,
            &FinishRecord {
                v: RECORD_VERSION,
                kind: "finish".to_string(),
                ts: Some(now_epoch_millis()),
                outcome: outcome.clone(),
            },
        );
        if let Some(sink) = self.sink.as_mut() {
            let _ = sink.flush();
        }
        Ok(())
    }
}
