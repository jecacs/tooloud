//! Scenario driver for the AI/MCP audit probe (rmcp 3.15.0 client over stdio).
//! Usage: lc_client <scenario> [args]   (see main)
use std::{process::Stdio, time::{Duration, Instant}};

use base64::Engine;
use rmcp::{
    RoleClient, ServiceExt,
    model::*,
    object,
    service::{ClientLifecycleMode, ClientServiceExt, PeerRequestOptions, RunningService},
    transport::{ConfigureCommandExt, TokioChildProcess},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::process::Command;

type Client = RunningService<RoleClient, ()>;

fn vm_hwm_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines().find(|l| l.starts_with("VmHWM:")).and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
    }).unwrap_or(0)
}

fn server_cmd(state: &str, epoch: &str, wire_prefix: Option<&str>) -> Command {
    let server = std::env::var("LC_SERVER_BIN").expect("LC_SERVER_BIN");
    match wire_prefix {
        None => Command::new(server).configure(|c| {
            c.env("LC_STATE", state).env("LC_EPOCH", epoch).stderr(Stdio::inherit());
        }),
        Some(prefix) => {
            let script = format!("tee {prefix}.client-to-server.jsonl | \"$0\" | tee {prefix}.server-to-client.jsonl");
            Command::new("/bin/sh").configure(|c| {
                c.arg("-c").arg(script).arg(server).env("LC_STATE", state).env("LC_EPOCH", epoch).stderr(Stdio::inherit());
            })
        }
    }
}

async fn connect(state: &str, epoch: &str, mode: &str, wire: Option<&str>) -> anyhow::Result<Client> {
    let transport = TokioChildProcess::new(server_cmd(state, epoch, wire))?;
    let lifecycle = match mode {
        "initialize" => ClientLifecycleMode::Initialize,
        "discover" => ClientLifecycleMode::Discover { preferred_versions: vec![ProtocolVersion::V_2026_07_28] },
        "auto" => ClientLifecycleMode::Auto { preferred_versions: vec![ProtocolVersion::V_2026_07_28], legacy_version: Some(ProtocolVersion::V_2025_11_25) },
        other => anyhow::bail!("unknown mode {other}"),
    };
    Ok(().serve_with_lifecycle(transport, lifecycle).await?)
}

async fn call(c: &Client, name: &'static str, args: Value) -> Value {
    let params = CallToolRequestParams::new(name).with_arguments(args.as_object().cloned().unwrap_or_default());
    match c.call_tool(params).await {
        Ok(r) => {
            let mut v = r.structured_content.clone().unwrap_or(Value::Null);
            if r.is_error == Some(true) { v["_is_error"] = json!(true); }
            v
        }
        Err(e) => json!({"_transport_error": e.to_string()}),
    }
}

async fn call_with_timeout(c: &Client, name: &'static str, args: Value, timeout: Duration) -> Value {
    let params = CallToolRequestParams::new(name).with_arguments(args.as_object().cloned().unwrap_or_default());
    let req = ClientRequest::CallToolRequest(CallToolRequest::new(params));
    let handle = c.peer().send_request_with_option(req, PeerRequestOptions::with_timeout(timeout)).await.unwrap();
    match handle.await_response().await {
        Ok(ServerResult::CallToolResult(r)) => r.structured_content.unwrap_or(Value::Null),
        Ok(other) => json!({"_unexpected": format!("{other:?}")}),
        Err(e) => json!({"_transport_error": e.to_string()}),
    }
}

fn log(step: &str, v: &Value) { println!("{}", json!({"step": step, "result": v})); }

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let scenario = args.get(1).map(String::as_str).unwrap_or("all");
    let dir = std::env::var("LC_DIR").unwrap_or_else(|_| ".".into());
    match scenario {
        // X6: which protocol version the SDK really negotiates in each lifecycle mode, with wire capture
        "negotiate" => {
            for mode in ["initialize", "discover", "auto"] {
                let state = format!("{dir}/neg-{mode}.json");
                let _ = std::fs::remove_file(&state);
                let wire = format!("{dir}/wire-{mode}");
                let c = connect(&state, "epoch-1", mode, Some(&wire)).await?;
                let info = c.peer_info().map(|i| json!({"server_protocol_version": i.protocol_version.to_string(), "server": i.server_info.as_ref().map(|s| s.name.clone())}));
                let ctx = call(&c, "get_context", json!({})).await;
                log(&format!("negotiate/{mode}"), &json!({"peer_info": info, "server_view": {"negotiated_protocol": ctx["negotiated_protocol"], "request_meta_keys": ctx["request_meta_keys"]}}));
                c.cancel().await?;
            }
        }
        // X1: idempotency, lost reply, changed arguments, reconnect to the same "desktop"
        "idempotency" => {
            let state = format!("{dir}/idem.json");
            let _ = std::fs::remove_file(&state);
            let wire = format!("{dir}/wire-idem");
            let c = connect(&state, "epoch-1", "auto", Some(&wire)).await?;
            let ctx = call(&c, "get_context", json!({})).await;
            let base = ctx["revision"].as_u64().unwrap();
            log("idem/context", &ctx);
            let op = json!({"project_id": "proj-A", "operation_id": "op-1", "base_revision": base, "bar": 2, "fret": 2, "conflict": "document"});
            let mut slow = op.clone();
            slow["delay_after_commit_ms"] = json!(1500);
            let t0 = Instant::now();
            let lost = call_with_timeout(&c, "apply_edit", slow, Duration::from_millis(300)).await;
            log("idem/first_call_client_timeout_300ms", &json!({"reply": lost, "elapsed_ms": t0.elapsed().as_millis() as u64}));
            tokio::time::sleep(Duration::from_millis(200)).await;
            log("idem/context_after_lost_reply", &call(&c, "get_context", json!({})).await);
            log("idem/identical_retry_same_connection", &call(&c, "apply_edit", op.clone()).await);
            let mut changed = op.clone();
            changed["fret"] = json!(3);
            log("idem/same_op_changed_args", &call(&c, "apply_edit", changed).await);
            c.cancel().await?; // bridge process exits
            let c2 = connect(&state, "epoch-1", "auto", None).await?; // new bridge, same desktop state
            log("idem/identical_retry_after_reconnect", &call(&c2, "apply_edit", op.clone()).await);
            log("idem/context_after_reconnect", &call(&c2, "get_context", json!({})).await);
            c2.cancel().await?;
        }
        // X2: whole-document optimistic concurrency versus region-scoped read sets
        "conflict" => {
            let state = format!("{dir}/conflict.json");
            let _ = std::fs::remove_file(&state);
            let c = connect(&state, "epoch-1", "auto", None).await?;
            let base = call(&c, "get_context", json!({})).await["revision"].as_u64().unwrap();
            log("conflict/human_edits_bar3", &call(&c, "human_edit", json!({"bar": 3, "fret": 5})).await);
            let mk = |id: &str, bar: u32, mode: &str, read: Vec<u32>| json!({"project_id": "proj-A", "operation_id": id, "base_revision": base, "bar": bar, "fret": 2, "conflict": mode, "read_bars": read});
            log("conflict/document_mode_bar2", &call(&c, "apply_edit", mk("c-doc", 2, "document", vec![2])).await);
            log("conflict/region_mode_bar2_reads_2", &call(&c, "apply_edit", mk("c-reg", 2, "region", vec![2])).await);
            log("conflict/region_mode_bar4_reads_3_4", &call(&c, "apply_edit", mk("c-reg2", 4, "region", vec![3, 4])).await);
            log("conflict/region_mode_bar3_true_conflict", &call(&c, "apply_edit", mk("c-reg3", 3, "region", vec![3])).await);
            // starvation loop: the agent reads at revision r, the human edits an unrelated bar (1) before every apply.
            let (mut doc_ok, mut reg_ok) = (0, 0);
            for i in 0..20 {
                for (mode, counter) in [("document", &mut doc_ok), ("region", &mut reg_ok)] {
                    let r = call(&c, "get_context", json!({})).await["revision"].as_u64().unwrap();
                    call(&c, "human_edit", json!({"bar": 1, "fret": (i % 5) as u8})).await;
                    let v = call(&c, "apply_edit", json!({"project_id": "proj-A", "operation_id": format!("s-{mode}-{i}"), "base_revision": r, "bar": 2, "fret": (i % 7) as u8, "conflict": mode, "read_bars": [2]})).await;
                    if v["status"] == "applied" { *counter += 1; }
                }
            }
            log("conflict/starvation_20_attempts_unrelated_human_edit_each_time", &json!({"document_mode_applied": doc_ok, "region_mode_applied": reg_ok}));
            c.cancel().await?;
        }
        // X3: scope enforcement and revocation (also: replay after revocation)
        "scope" => {
            let state = format!("{dir}/scope.json");
            let _ = std::fs::remove_file(&state);
            let c = connect(&state, "epoch-1", "auto", None).await?;
            log("scope/read_1_4", &call(&c, "read_passage", json!({"project_id": "proj-A", "from_bar": 1, "to_bar": 4})).await);
            log("scope/read_3_6", &call(&c, "read_passage", json!({"project_id": "proj-A", "from_bar": 3, "to_bar": 6})).await);
            log("scope/read_wrong_project", &call(&c, "read_passage", json!({"project_id": "proj-B", "from_bar": 1, "to_bar": 2})).await);
            log("scope/write_bar6", &call(&c, "apply_edit", json!({"project_id": "proj-A", "operation_id": "w6", "base_revision": 1, "bar": 6, "fret": 1, "conflict": "document"})).await);
            let op = json!({"project_id": "proj-A", "operation_id": "w2", "base_revision": 1, "bar": 2, "fret": 1, "conflict": "document"});
            log("scope/write_bar2", &call(&c, "apply_edit", op.clone()).await);
            log("scope/user_revokes", &call(&c, "revoke", json!({})).await);
            log("scope/read_after_revoke", &call(&c, "read_passage", json!({"project_id": "proj-A", "from_bar": 1, "to_bar": 1})).await);
            log("scope/replay_committed_op_after_revoke", &call(&c, "apply_edit", op).await);
            log("scope/malformed_args", &call(&c, "read_passage", json!({"project_id": "proj-A", "from_bar": "x"})).await);
            c.cancel().await?;
        }
        // X4: cancellation of a long job, and cancellation racing completion
        "cancel" => {
            let state = format!("{dir}/cancel.json");
            let _ = std::fs::remove_file(&state);
            let c = connect(&state, "epoch-1", "auto", None).await?;
            for (job, secs, cancel_after_ms) in [("render-10s", 10u64, 500u64), ("render-0s", 0, 500)] {
                let params = CallToolRequestParams::new("long_render").with_arguments(object!({"job": job, "seconds": secs}));
                let req = ClientRequest::CallToolRequest(CallToolRequest::new(params));
                let handle = c.peer().send_request_with_option(req, PeerRequestOptions::no_options()).await?;
                tokio::time::sleep(Duration::from_millis(cancel_after_ms)).await;
                let t0 = Instant::now();
                handle.cancel(Some("user cancelled".into())).await?;
                // observe what the server recorded
                let mut status = Value::Null;
                for _ in 0..40 {
                    status = call(&c, "get_job", json!({"job": job})).await;
                    if status["status"] != "unknown" { break; }
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                log(&format!("cancel/{job}"), &json!({"job_status": status, "client_ms_from_cancel_to_observed": t0.elapsed().as_millis() as u64}));
            }
            c.cancel().await?;
        }
        // X5: audio content block of a given raw size; one process per size for clean memory numbers
        "audio" => {
            let raw: usize = args[2].parse()?;
            let state = format!("{dir}/audio.json");
            let c = connect(&state, "epoch-1", "auto", None).await?;
            let hwm0 = vm_hwm_kb();
            let t0 = Instant::now();
            let params = CallToolRequestParams::new("audio_blob").with_arguments(object!({"raw_bytes": raw}));
            let req = ClientRequest::CallToolRequest(CallToolRequest::new(params));
            let handle = c.peer().send_request_with_option(req, PeerRequestOptions::with_timeout(Duration::from_secs(60))).await?;
            let res = handle.await_response().await;
            let elapsed = t0.elapsed().as_millis() as u64;
            let out = match res {
                Ok(ServerResult::CallToolResult(r)) => {
                    let audio = r.content.iter().find_map(|b| b.as_audio().cloned());
                    let sc = r.structured_content.clone().unwrap_or(Value::Null);
                    match audio {
                        Some(a) => {
                            let bytes = base64::engine::general_purpose::STANDARD.decode(a.data.as_bytes())?;
                            let sha = format!("{:x}", Sha256::digest(&bytes));
                            json!({"ok": true, "decoded_bytes": bytes.len(), "sha_match": sc["sha256"] == json!(sha), "server": sc})
                        }
                        None => json!({"ok": false, "no_audio_block": true, "server": sc}),
                    }
                }
                Ok(other) => json!({"ok": false, "unexpected": format!("{other:?}").chars().take(300).collect::<String>()}),
                Err(e) => json!({"ok": false, "error": e.to_string()}),
            };
            log(&format!("audio/{raw}"), &json!({"requested_raw_bytes": raw, "roundtrip_ms": elapsed, "client_vmhwm_kb_before": hwm0, "client_vmhwm_kb_after": vm_hwm_kb(), "outcome": out}));
            c.cancel().await?;
        }
        other => anyhow::bail!("unknown scenario {other}"),
    }
    Ok(())
}
