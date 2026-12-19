//! Mock "desktop authority + bridge" MCP server for the AI/MCP audit (rmcp 3.15.0, stdio).
//! State is persisted to $LC_STATE so a second server process models a bridge reconnect
//! to the same running desktop (the file plays the role of the desktop's project service).
//! No DAW, no audio device, no model. Synthetic data only.
use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Instant};

use base64::Engine;
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    schemars, tool, tool_handler, tool_router,
    service::RequestContext,
    transport::stdio,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

#[derive(Serialize, Deserialize, Clone)]
struct Bar { fret: u8, version: u64 }

#[derive(Serialize, Deserialize, Clone)]
struct Receipt { args_digest: String, result: Value }

#[derive(Serialize, Deserialize, Clone)]
struct Grant { project_id: String, from_bar: u32, to_bar: u32, revoked: bool }

#[derive(Serialize, Deserialize, Clone)]
struct State {
    project_id: String,
    revision: u64,
    bars: Vec<Bar>,
    receipts: BTreeMap<String, Receipt>,
    grant: Grant,
    jobs: BTreeMap<String, Value>,
}

impl State {
    fn fresh() -> Self {
        State {
            project_id: "proj-A".into(),
            revision: 1,
            bars: (0..8).map(|_| Bar { fret: 0, version: 1 }).collect(),
            receipts: BTreeMap::new(),
            grant: Grant { project_id: "proj-A".into(), from_bar: 1, to_bar: 4, revoked: false },
            jobs: BTreeMap::new(),
        }
    }
}

#[derive(Clone)]
struct Lc {
    path: PathBuf,
    epoch: String,
    state: Arc<Mutex<State>>,
    tool_router: ToolRouter<Lc>,
}

fn save(path: &PathBuf, s: &State) {
    // write-then-rename with fsync: models "persist receipt with the document change before replying"
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::File::create(&tmp).unwrap();
    f.write_all(serde_json::to_vec(s).unwrap().as_slice()).unwrap();
    f.sync_all().unwrap();
    std::fs::rename(&tmp, path).unwrap();
}

fn vm_hwm_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
    }).unwrap_or(0)
}

fn err(v: Value) -> Result<CallToolResult, McpError> { Ok(CallToolResult::structured_error(v)) }
fn ok(v: Value) -> Result<CallToolResult, McpError> { Ok(CallToolResult::structured(v)) }

#[derive(Deserialize, schemars::JsonSchema)]
struct ReadPassage { project_id: String, from_bar: u32, to_bar: u32 }

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
struct ApplyEdit {
    project_id: String,
    operation_id: String,
    base_revision: u64,
    bar: u32,
    fret: u8,
    /// "document": whole-document optimistic check. "region": only bars in read_bars (plus target) must be unchanged since base.
    conflict: String,
    #[serde(default)]
    read_bars: Vec<u32>,
    /// test hook: sleep after durable commit, before replying (models a reply that is lost)
    #[serde(default)]
    delay_after_commit_ms: u64,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct HumanEdit { bar: u32, fret: u8 }

#[derive(Deserialize, schemars::JsonSchema)]
struct LongRender { job: String, seconds: u64 }

#[derive(Deserialize, schemars::JsonSchema)]
struct JobQuery { job: String }

#[derive(Deserialize, schemars::JsonSchema)]
struct AudioBlob { raw_bytes: usize }

#[tool_router]
impl Lc {
    fn new(path: PathBuf, epoch: String) -> Self {
        let state = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(State::fresh);
        save(&path, &state);
        Lc { path, epoch, state: Arc::new(Mutex::new(state)), tool_router: Self::tool_router() }
    }

    #[tool(description = "Selected project, revision, per-bar versions and grant")]
    async fn get_context(&self, ctx: RequestContext<RoleServer>) -> Result<CallToolResult, McpError> {
        let s = self.state.lock().await;
        ok(json!({"project_id": s.project_id, "app_epoch": self.epoch, "revision": s.revision,
            "bar_versions": s.bars.iter().map(|b| b.version).collect::<Vec<_>>(),
            "frets": s.bars.iter().map(|b| b.fret).collect::<Vec<_>>(),
            "grant": {"from_bar": s.grant.from_bar, "to_bar": s.grant.to_bar, "revoked": s.grant.revoked},
            "negotiated_protocol": ctx.protocol_version().map(|v| v.to_string()),
            "request_meta_keys": ctx.meta.keys().cloned().collect::<Vec<_>>()}))
    }

    #[tool(description = "Read a bounded passage; denied outside the granted bar range")]
    async fn read_passage(&self, Parameters(p): Parameters<ReadPassage>) -> Result<CallToolResult, McpError> {
        let s = self.state.lock().await;
        if p.project_id != s.project_id { return err(json!({"status": "wrong_project"})); }
        if s.grant.revoked { return err(json!({"status": "revoked"})); }
        if p.from_bar < s.grant.from_bar || p.to_bar > s.grant.to_bar || p.from_bar > p.to_bar {
            return err(json!({"status": "out_of_scope", "granted": [s.grant.from_bar, s.grant.to_bar]}));
        }
        let bars: Vec<Value> = (p.from_bar..=p.to_bar).map(|b| {
            let bar = &s.bars[(b - 1) as usize];
            json!({"bar": b, "fret": bar.fret, "version": bar.version})
        }).collect();
        ok(json!({"status": "ok", "revision": s.revision, "bars": bars}))
    }

    #[tool(description = "Apply a typed edit with operation id, base revision and conflict mode")]
    async fn apply_edit(&self, Parameters(p): Parameters<ApplyEdit>, ctx: RequestContext<RoleServer>) -> Result<CallToolResult, McpError> {
        let digest = {
            let mut q = serde_json::to_value(&p).unwrap();
            q.as_object_mut().unwrap().remove("delay_after_commit_ms"); // transport hint, not part of the operation
            format!("{:x}", Sha256::digest(serde_json::to_vec(&q).unwrap()))
        };
        let result = {
            let mut s = self.state.lock().await;
            if p.project_id != s.project_id { return err(json!({"status": "wrong_project"})); }
            // 1. authorization before anything else (also on replay)
            if s.grant.revoked { return err(json!({"status": "revoked"})); }
            if p.bar < s.grant.from_bar || p.bar > s.grant.to_bar { return err(json!({"status": "out_of_scope"})); }
            // 2. receipt lookup before stale check
            if let Some(r) = s.receipts.get(&p.operation_id) {
                if r.args_digest == digest {
                    let mut v = r.result.clone();
                    v["replayed"] = json!(true);
                    return ok(v);
                }
                return err(json!({"status": "operation_id_conflict", "operation_id": p.operation_id}));
            }
            // 3. conflict detection
            let mut touched: Vec<u32> = p.read_bars.clone();
            touched.push(p.bar);
            let stale = match p.conflict.as_str() {
                "document" => p.base_revision != s.revision,
                "region" => p.base_revision > s.revision || touched.iter().any(|b| s.bars[(*b - 1) as usize].version > p.base_revision),
                _ => return err(json!({"status": "bad_conflict_mode"})),
            };
            if stale {
                return err(json!({"status": "stale", "revision": s.revision, "mode": p.conflict}));
            }
            s.revision += 1;
            let rev = s.revision;
            let bar = &mut s.bars[(p.bar - 1) as usize];
            bar.fret = p.fret;
            bar.version = rev;
            let result = json!({"status": "applied", "transaction_id": format!("tx-{rev}"), "revision": rev, "app_epoch": self.epoch});
            s.receipts.insert(p.operation_id.clone(), Receipt { args_digest: digest, result: result.clone() });
            save(&self.path, &s); // durable receipt together with the change, before replying
            result
        };
        if p.delay_after_commit_ms > 0 {
            tokio::select! {
                _ = tokio::time::sleep(std::time::Duration::from_millis(p.delay_after_commit_ms)) => {}
                _ = ctx.ct.cancelled() => {
                    eprintln!("[server] apply_edit {} cancelled AFTER commit; reply will be dropped", p.operation_id);
                }
            }
        }
        ok(result)
    }

    #[tool(description = "Simulates a manual edit in the desktop UI (test hook)")]
    async fn human_edit(&self, Parameters(p): Parameters<HumanEdit>) -> Result<CallToolResult, McpError> {
        let mut s = self.state.lock().await;
        s.revision += 1;
        let rev = s.revision;
        let bar = &mut s.bars[(p.bar - 1) as usize];
        bar.fret = p.fret;
        bar.version = rev;
        save(&self.path, &s);
        ok(json!({"revision": rev}))
    }

    #[tool(description = "Simulates the user revoking the grant in the desktop UI (test hook)")]
    async fn revoke(&self) -> Result<CallToolResult, McpError> {
        let mut s = self.state.lock().await;
        s.grant.revoked = true;
        save(&self.path, &s);
        ok(json!({"revoked": true}))
    }

    #[tool(description = "Long cooperative job; checks the request cancellation token every 50 ms")]
    async fn long_render(&self, Parameters(p): Parameters<LongRender>, ctx: RequestContext<RoleServer>) -> Result<CallToolResult, McpError> {
        let start = Instant::now();
        let steps = p.seconds * 20;
        for i in 0..steps {
            if ctx.ct.is_cancelled() {
                let mut s = self.state.lock().await;
                s.jobs.insert(p.job.clone(), json!({"status": "cancelled", "at_ms": start.elapsed().as_millis() as u64, "step": i}));
                save(&self.path, &s);
                eprintln!("[server] job {} observed cancellation at {} ms", p.job, start.elapsed().as_millis());
                return err(json!({"status": "cancelled"}));
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let mut s = self.state.lock().await;
        s.jobs.insert(p.job.clone(), json!({"status": "completed", "at_ms": start.elapsed().as_millis() as u64}));
        save(&self.path, &s);
        ok(json!({"status": "completed"}))
    }

    #[tool(description = "Job status recorded by the server")]
    async fn get_job(&self, Parameters(p): Parameters<JobQuery>) -> Result<CallToolResult, McpError> {
        let s = self.state.lock().await;
        ok(s.jobs.get(&p.job).cloned().unwrap_or(json!({"status": "unknown"})))
    }

    #[tool(description = "Return a synthetic PCM16 mono 48 kHz WAV of raw_bytes total size as an audio content block")]
    async fn audio_blob(&self, Parameters(p): Parameters<AudioBlob>) -> Result<CallToolResult, McpError> {
        let t0 = Instant::now();
        let frames = (p.raw_bytes.saturating_sub(44)) / 2;
        let mut buf = Vec::with_capacity(44 + frames * 2);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&((36 + frames * 2) as u32).to_le_bytes());
        buf.extend_from_slice(b"WAVEfmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&48000u32.to_le_bytes());
        buf.extend_from_slice(&96000u32.to_le_bytes());
        buf.extend_from_slice(&2u16.to_le_bytes());
        buf.extend_from_slice(&16u16.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&((frames * 2) as u32).to_le_bytes());
        for i in 0..frames {
            let v = ((i as f64 * 2.0 * std::f64::consts::PI * 440.0 / 48000.0).sin() * 8000.0) as i16;
            buf.extend_from_slice(&v.to_le_bytes());
        }
        let sha = format!("{:x}", Sha256::digest(&buf));
        let b64 = base64::engine::general_purpose::STANDARD.encode(&buf);
        let mut r = CallToolResult::structured(json!({"raw_bytes": buf.len(), "base64_bytes": b64.len(), "sha256": sha,
            "seconds_at_48k_mono16": frames as f64 / 48000.0, "encode_ms": t0.elapsed().as_millis() as u64,
            "server_vmhwm_kb": vm_hwm_kb()}));
        r.content.push(ContentBlock::audio(b64, "audio/wav"));
        Ok(r)
    }
}

#[tool_handler]
impl ServerHandler for Lc {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("lc-mock", "0.0.0"))
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let path = PathBuf::from(std::env::var("LC_STATE").expect("LC_STATE"));
    let epoch = std::env::var("LC_EPOCH").unwrap_or_else(|_| "epoch-1".into());
    let service = Lc::new(path, epoch).serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
