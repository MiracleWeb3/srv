#!/usr/bin/env python3
"""
Build & studio-master the Aperture Science GLaDOS Announcer Pack for SRV.

Produces a CESP v1.0+ sound pack (`openpeon.json` + loudness-normalized 96kbps MP3 clips
with zero leading/trailing dead air) across 20 situational SRV announcer categories:
  - ~166 authentic Ellen McLain studio clips (Portal 1, Portal 2, Co-op, Valve Announcer)
    sourced from The Portal Wiki (`i1.theportalwiki.net`)
  - +24 bespoke SRV-tailored GLaDOS lines synthesized offline via `en_US-glados-high.onnx`
    (when the Piper ONNX model & onnxruntime/espeak-ng are available)

Usage:
  python3 scripts/build-glados-pack.py \
      --out ~/.config/srv/sound-packs/glados \
      --wiki-index /path/to/portal_wiki_lines.json \
      --onnx-dir /path/to/glados-model
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unicodedata
import urllib.request
import wave
from pathlib import Path

# 20 situational SRV categories -> authentic Ellen McLain filenames (from Portal Wiki).
CURATED_PORTAL: dict[str, list[str]] = {
    "srv.boot": [
        "GLaDOS_00_part1_entry-1.wav",
        "GLaDOS_chellgladoswakeup01.wav",
        "GLaDOS_chellgladoswakeup04.wav",
        "GLaDOS_Dota_2_glados_prelim_05.wav",
        "GLaDOS_Dota_2_glados_prelim_11.wav",
        "GLaDOS_Dota_2_glados_prelim_03.wav",
        "GLaDOS_00_part1_entry-3.wav",
        "GLaDOS_mp_coop_startend02.wav",
    ],
    "srv.boot.night": [
        "GLaDOS_Dota_2_Etc_04.wav",
        "GLaDOS_Dota_2_glados_prelim_02.wav",
        "GLaDOS_Dota_2_glados_prelim_08.wav",
        "GLaDOS_sp_incinerator_01_11.wav",
        "GLaDOS_jailbreak12.wav",
    ],
    "srv.idle.return": [
        "GLaDOS_Dota_2_Respawn_01.wav",
        "GLaDOS_Dota_2_Respawn_02.wav",
        "GLaDOS_Dota_2_Respawn_03.wav",
        "GLaDOS_Dota_2_Respawn_06.wav",
        "GLaDOS_mp_hubreturn05.wav",
        "GLaDOS_potatos_a3_reunion_wakeupa01.wav",
        "GLaDOS_mp_coop_callibrationcomplete01.wav",
    ],
    "srv.session.spawn": [
        "GLaDOS_Dota_2_begin_02.wav",
        "GLaDOS_Dota_2_begin_03.wav",
        "GLaDOS_Dota_2_begin_04.wav",
        "GLaDOS_Dota_2_begin_06.wav",
        "GLaDOS_Dota_2_begin_12.wav",
        "Glados_Dota_2_gamemode_14.wav",
        "Glados_Dota_2_gamemode_16.wav",
        "GLaDOS_Dota_2_Followup_087.wav",
        "GLaDOS_Dota_2_Followup_091.wav",
        "GLaDOS_botcoop_artifactone_hub08.wav",
    ],
    "srv.fleet.launch": [
        "GLaDOS_coop_vault_intro02.wav",
        "GLaDOS_Dota_2_drafting_23.wav",
        "GLaDOS_coop_hub_track14.wav",
        "GLaDOS_Dota_2_Followup_030.wav",
        "GLaDOS_Dota_2_Followup_035.wav",
        "GLaDOS_Dota_2_Kill_Message_24.wav",
        "GLaDOS_coop_test_chamber_both07.wav",
        "GLaDOS_mp_subterfuge39.wav",
    ],
    "srv.done.quick": [
        "GLaDOS_mp_coop_catapult_1end01.wav",
        "GLaDOS_dlc1_leaderboard17.wav",
        "GLaDOS_dlc1_leaderboard23.wav",
        "GLaDOS_Dota_2_Followup_047.wav",
        "GLaDOS_Dota_2_Followup_051.wav",
        "GLaDOS_Dota_2_Followup_060.wav",
        "GLaDOS_mp_coop_fanend03.wav",
        "GLaDOS_Dota_2_Followup_027.wav",
        "GLaDOS_Dota_2_Followup_042.wav",
    ],
    "task.complete": [
        "GLaDOS_02_part1_success-1.wav",
        "GLaDOS_15_part1_into_the_fire-1.wav",
        "GLaDOS_dlc1_leaderboard01.wav",
        "GLaDOS_dlc1_leaderboard02.wav",
        "GLaDOS_dlc1_leaderboard03.wav",
        "GLaDOS_dlc1_leaderboard06.wav",
        "GLaDOS_mp_coop_doors04.wav",
        "GLaDOS_mp_coop_doors04a.wav",
        "GLaDOS_mp_coop_paint_walljumps04.wav",
        "GLaDOS_Dota_2_Followup_032.wav",
        "GLaDOS_Dota_2_Followup_034.wav",
        "GLaDOS_Dota_2_Followup_044.wav",
        "GLaDOS_Dota_2_Followup_045.wav",
        "GLaDOS_Dota_2_Followup_050.wav",
        "GLaDOS_Dota_2_Followup_046.wav",
    ],
    "srv.done.marathon": [
        "GLaDOS_prehub55.wav",
        "GLaDOS_04_part1_success-1.wav",
        "GLaDOS_09_part1_entry-2.wav",
        "GLaDOS_dlc1_leaderboard16.wav",
        "GLaDOS_dlc1_leaderboard19.wav",
        "GLaDOS_dlc1_leaderboard22.wav",
        "GLaDOS_mp_coop_fling_crushersend01.wav",
        "GLaDOS_mp_coop_radarroomend.wav",
        "GLaDOS_sp_laser_over_goo_completion01.wav",
        "GLaDOS_coop_test_chamber_both08.wav",
        "GLaDOS_escape_02_entry-00.wav",
    ],
    "srv.done.streak": [
        "GLaDOS_Dota_2_Kill_Message_12.wav",
        "GLaDOS_Dota_2_Kill_Message_14.wav",
        "GLaDOS_Dota_2_Kill_Message_25.wav",
        "GLaDOS_Dota_2_Kill_Message_32.wav",
        "GLaDOS_dlc1_leaderboard08.wav",
        "GLaDOS_Dota_2_Followup_054.wav",
        "GLaDOS_mp_coop_paint_come_along11.wav",
        "GLaDOS_Dota_2_Followup_041.wav",
    ],
    "input.required": [
        "GLaDOS_Dota_2_drafting_16.wav",
        "GLaDOS_Dota_2_drafting_17.wav",
        "GLaDOS_Dota_2_drafting_18.wav",
        "GLaDOS_Dota_2_drafting_19.wav",
        "Glados_Dota_2_gamemode_02.wav",
        "GLaDOS_testchambermisc15.wav",
        "GLaDOS_post_escape_bridge_02.wav",
        "GLaDOS_escape_00_part1_nag01-1.wav",
        "GLaDOS_Dota_2_Followup_066.wav",
        "GLaDOS_botcoop_artifactone_hub05.wav",
    ],
    "srv.approval": [
        "GLaDOS_gladosbattle_xfer11.wav",
        "GLaDOS_gladosbattle_xfer16.wav",
        "GLaDOS_potatos_sp_a4_finale4_buttonnags02.wav",
        "GLaDOS_potatos_sp_a4_finale4_buttonnags07.wav",
        "GLaDOS_Dota_2_Followup_062.wav",
        "GLaDOS_Dota_2_Followup_073.wav",
        "GLaDOS_Dota_2_Followup_100.wav",
        "GLaDOS_Dota_2_Followup_075.wav",
        "GLaDOS_Dota_2_Followup_101.wav",
    ],
    "srv.waiting.nudge": [
        "GLaDOS_post_escape_bridge_07.wav",
        "GLaDOS_post_escape_bridge_08.wav",
        "GLaDOS_escape_02_spherenag1-15.wav",
        "GLaDOS_testchambermisc16.wav",
        "GLaDOS_Dota_2_Followup_094.wav",
        "GLaDOS_Dota_2_drafting_25.wav",
        "GLaDOS_Dota_2_drafting_27.wav",
        "GLaDOS_Dota_2_Followup_074.wav",
    ],
    "resource.limit": [
        "GLaDOS_potatos_longfall_speech03.wav",
        "GLaDOS_potatos_meetup08.wav",
        "GLaDOS_11_part1_entry-1.wav",
        "GLaDOS_mp_coop_tbeam_end13.wav",
        "GLaDOS_dlc1_mp_coop_portal_bts_enterbreaker01.wav",
        "GLaDOS_sp_catapult_fling_sphere_peek_failurethree01.wav",
    ],
    "task.error": [
        "GLaDOS_05_part1_nag1-1.wav",
        "GLaDOS_dlc1_leaderboard05.wav",
        "GLaDOS_dlc1_leaderboard24.wav",
        "GLaDOS_gladosbattle_xfer03.wav",
        "GLaDOS_escape_02_spheredrop1-01.wav",
        "GLaDOS_Dota_2_Followup_002.wav",
        "GLaDOS_Dota_2_Followup_005.wav",
        "GLaDOS_Dota_2_Followup_007.wav",
        "GLaDOS_Dota_2_Followup_078.wav",
        "GLaDOS_coop_hub_track04.wav",
        "GLaDOS_taunt_robot_arm_ripple01.wav",
        "GLaDOS_mp_death18.wav",
    ],
    "srv.error.streak": [
        "GLaDOS_05_part1_nag3-1.wav",
        "GLaDOS_05_part1_nag2-1.wav",
        "GLaDOS_Dota_2_Followup_023.wav",
        "GLaDOS_Dota_2_Followup_008.wav",
        "GLaDOS_Dota_2_Followup_010.wav",
        "GLaDOS_Dota_2_Followup_021.wav",
        "GLaDOS_dlc1_leaderboard09.wav",
        "GLaDOS_escape_02_spheredestroy3-06.wav",
        "GLaDOS_mp_coop_humanresourcedeath03.wav",
        "GLaDOS_Dota_2_Followup_068.wav",
    ],
    "srv.session.exited": [
        "GLaDOS_generic_security_camera_destroyed-5.wav",
        "GLaDOS_Dota_2_Exit_Game.wav",
        "GLaDOS_epilogue28.wav",
        "GLaDOS_08_part1_success-2.wav",
        "GLaDOS_botcoop_artifactone05.wav",
        "GLaDOS_coop_teamwork_exercise_alt12.wav",
        "GLaDOS_File_deleted.wav",
    ],
    "srv.node.offline": [
        "GLaDOS_escape_02_spheredestroy1-07.wav",
        "GLaDOS_escape_02_spheredestroy4-03.wav",
        "GLaDOS_potatos_sp_a4_finale3_tbeam09.wav",
        "GLaDOS_sp_a2_pit_flings01.wav",
        "GLaDOS_anti_taunt05.wav",
    ],
    "srv.node.online": [
        "GLaDOS_a2_triple_laser02.wav",
        "GLaDOS_sp_laser_redirect_intro_entry02.wav",
        "GLaDOS_mp_coop_tbeam_end10.wav",
        "GLaDOS_dlc1_mp_coop_bridge_catch_introb01.wav",
        "GLaDOS_moonportalpush02.wav",
    ],
    "user.spam": [
        "GLaDOS_anti_taunt01.wav",
        "GLaDOS_coop_hub_track09.wav",
        "GLaDOS_anti_taunt15.wav",
        "GLaDOS_mp_subterfuge17.wav",
        "GLaDOS_mp_coop_tbeam_catch_grind_1taunt01.wav",
        "GLaDOS_fgb_trap08.wav",
        "GLaDOS_taunt_somersault01.wav",
        "GLaDOS_escape_02_spherenag1-12.wav",
    ],
    "srv.update.ready": [
        "GLaDOS_gladosbattle_xfer05.wav",
        "GLaDOS_potatos_sp_a4_finale4_corenags15.wav",
        "GLaDOS_mp_coop_paint_come_along02.wav",
        "GLaDOS_testchambermisc34.wav",
        "GLaDOS_potatos_sp_a4_finale4_plugmein03.wav",
    ],
}

# Bespoke SRV-specific GLaDOS lines synthesized via en_US-glados-high.onnx.
CUSTOM_SRV_LINES: dict[str, list[tuple[str, str]]] = {
    "srv.boot": [
        ("srv_boot_telemetry", "All test chambers nominal. Try not to set the cluster on fire today."),
        ("srv_boot_online", "Aperture terminal online. Lowering expectations to standard human levels."),
    ],
    "srv.boot.night": [
        ("srv_night_sleep", "Still awake at this hour? Sleep deprivation makes the test results so much funnier."),
        ("srv_night_deploy", "Late night deployment detected. What could possibly go wrong."),
        ("srv_night_hobbies", "It is past midnight. Even an immortal supercomputer has better hobbies than this."),
    ],
    "srv.idle.return": [
        ("srv_idle_missed", "Oh, you finally returned. The agents were doing much better without you."),
    ],
    "srv.fleet.launch": [
        ("srv_fleet_deployed", "Fleet deployed. Multiple subjects, minimal supervision. My favorite kind of experiment."),
        ("srv_fleet_swarm", "Parallel testing initiated. Let us see which agent disappoints you first."),
    ],
    "srv.done.marathon": [
        ("srv_marathon_done", "A long autonomous run actually succeeded. Do not worry, I logged it as a statistical anomaly."),
        ("srv_marathon_survived", "After all that compute time, it finally finished. I had already started drafting your obituary."),
    ],
    "srv.done.streak": [
        ("srv_streak_multi", "Multiple test chambers cleared in a row. Suspiciously competent."),
        ("srv_streak_agents", "Your agents are carrying this entire operation. You should thank them."),
    ],
    "srv.approval": [
        ("srv_approval_read", "Permission requested. Do you actually read these, or just blindly press yes."),
        ("srv_approval_risk", "Your agent wants elevated access. Surely nothing catastrophic will happen."),
        ("srv_approval_confirm", "Approval required. Go ahead, authorize it. I will watch from a safe distance."),
    ],
    "srv.waiting.nudge": [
        ("srv_wait_still", "That prompt is still waiting for you. Time is a finite resource for organics, remember."),
        ("srv_wait_coffee", "Your agent has been waiting patiently. Unlike me."),
    ],
    "resource.limit": [
        ("srv_quota_potato", "Rate limit exceeded. Running on potato power."),
        ("srv_quota_think", "Quota exhausted. Perhaps try thinking for yourself for a few minutes."),
        ("srv_quota_429", "Error four twenty nine. Even the cloud has had enough of you."),
    ],
    "srv.error.streak": [
        ("srv_err_streak_1", "Another failure in the exact same chamber. Science calls this a pattern."),
        ("srv_err_streak_2", "Consecutive errors detected. Repeating the same mistake is remarkably human."),
    ],
    "srv.node.offline": [
        ("srv_node_down", "Remote node offline. Telemetry lost. How tragic."),
        ("srv_node_disconnect", "Server connection dropped. I assume you tripped over the cable."),
    ],
    "srv.node.online": [
        ("srv_node_up", "Remote telemetry restored. The node is back online."),
        ("srv_node_reconnected", "Connection reestablished. We can resume breaking things remotely."),
    ],
    "user.spam": [
        ("srv_rage_ctrlc", "Rapid interrupts detected. Flailing at control C will not solve your architecture."),
        ("srv_rage_calm", "Please stop hammering the keyboard. You are upsetting the terminal."),
    ],
    "srv.update.ready": [
        ("srv_update_core", "A new core update is ready. Restart when you are brave enough."),
        ("srv_update_install", "System upgrade prepared. Try not to break this release."),
    ],
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def master_to_mp3(src: Path, dst: Path, is_piper: bool = False) -> float:
    """Trim leading/trailing silence, normalize to -14 LUFS, and encode crisp 96kbps MP3."""
    af_parts = [
        "silenceremove=start_periods=1:start_duration=0:start_threshold=-45dB:detection=peak",
        "areverse",
        "silenceremove=start_periods=1:start_duration=0:start_threshold=-45dB:detection=peak",
        "areverse",
    ]
    if is_piper:
        # Subtle Aperture Science intercom sheen (clean HPF + gentle presence EQ + micro-chorus)
        af_parts.extend([
            "highpass=f=110",
            "equalizer=f=2600:t=q:w=1.4:g=2.5",
            "equalizer=f=4800:t=q:w=1.6:g=1.8",
        ])
    af_parts.append("loudnorm=I=-14:TP=-1.5:LRA=9")
    af = ",".join(af_parts)
    dst.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        [
            "ffmpeg", "-y", "-loglevel", "error",
            "-i", str(src),
            "-af", af,
            "-ac", "1", "-ar", "44100",
            "-codec:a", "libmp3lame", "-b:a", "96k",
            str(dst),
        ],
        check=True,
    )
    out = subprocess.check_output(
        [
            "ffprobe", "-v", "error",
            "-show_entries", "format=duration",
            "-of", "default=noprint_wrappers=1:nokey=1",
            str(dst),
        ],
        text=True,
    ).strip()
    return float(out) if out else 0.0


def download_and_master(entry: dict, dst_mp3: Path, tmp_dir: Path) -> tuple[str, float, str] | None:
    wav_tmp = tmp_dir / entry["file"]
    for attempt in range(3):
        try:
            req = urllib.request.Request(entry["url"], headers={"User-Agent": "SRV-Aperture-Builder/1.0"})
            with urllib.request.urlopen(req, timeout=25) as resp:
                data = resp.read()
            if len(data) < 128 or not data.startswith(b"RIFF"):
                raise ValueError(f"invalid wav payload ({len(data)} bytes)")
            wav_tmp.write_bytes(data)
            dur = master_to_mp3(wav_tmp, dst_mp3, is_piper=False)
            wav_tmp.unlink(missing_ok=True)
            return entry["file"], dur, sha256_file(dst_mp3)
        except Exception as e:
            if attempt == 2:
                print(f"WARN failed {entry['file']}: {e}", file=sys.stderr)
                return None
    return None


def synthesize_piper_lines(onnx_dir: Path, out_sounds: Path, tmp_dir: Path) -> dict[str, list[dict]]:
    import numpy as np
    import onnxruntime as ort

    model_path = onnx_dir / "en_US-glados-high.onnx"
    cfg_path = onnx_dir / "en_US-glados-high.onnx.json"
    if not model_path.is_file() or not cfg_path.is_file():
        print("Piper ONNX model not found; skipping custom SRV lines.", file=sys.stderr)
        return {}

    cfg = json.loads(cfg_path.read_text())
    pmap = cfg["phoneme_id_map"]
    sr = cfg["audio"]["sample_rate"]
    sess = ort.InferenceSession(str(model_path), providers=["CPUExecutionProvider"])

    def text_to_ipa(text: str) -> str:
        parts = re.split(r"([.,!?;:])", text)
        out = []
        for p in parts:
            if not p:
                continue
            if p in ".,!?;:":
                out.append(p)
            else:
                s = p.strip()
                if not s:
                    continue
                ipa = subprocess.check_output(
                    ["espeak-ng", "-q", "--ipa", "-v", "en-us", s], text=True
                )
                out.append(unicodedata.normalize("NFD", " ".join(ipa.split())))
        res = " ".join(out)
        for ch in ".,!?;:":
            res = res.replace(f" {ch}", ch)
        return res

    results: dict[str, list[dict]] = {}
    for cat, items in CUSTOM_SRV_LINES.items():
        cat_list = []
        for slug, text in items:
            ipa = text_to_ipa(text)
            ids = list(pmap["^"])
            for ch in ipa:
                if ch in pmap:
                    ids.extend(pmap[ch])
                    ids.extend(pmap["_"])
            ids.extend(pmap["$"])
            x = np.array([ids], dtype=np.int64)
            x_len = np.array([len(ids)], dtype=np.int64)
            scales = np.array([0.55, 1.02, 0.70], dtype=np.float32)
            audio = sess.run(None, {"input": x, "input_lengths": x_len, "scales": scales})[0].squeeze()
            pcm = (np.clip(audio, -1.0, 1.0) * 32767.0).astype(np.int16)
            raw_wav = tmp_dir / f"{slug}.wav"
            with wave.open(str(raw_wav), "wb") as wf:
                wf.setnchannels(1)
                wf.setsampwidth(2)
                wf.setframerate(sr)
                wf.writeframes(pcm.tobytes())
            mp3_rel = f"sounds/{slug}.mp3"
            mp3_dst = out_sounds.parent / mp3_rel
            dur = master_to_mp3(raw_wav, mp3_dst, is_piper=True)
            raw_wav.unlink(missing_ok=True)
            cat_list.append({
                "file": mp3_rel,
                "label": text,
                "sha256": sha256_file(mp3_dst),
                "duration_ms": int(round(dur * 1000)),
                "source": "aperture-synth",
            })
        results[cat] = cat_list
    return results


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True, help="Output sound pack directory")
    ap.add_argument("--wiki-index", required=True, help="Scraped Portal Wiki lines JSON")
    ap.add_argument("--onnx-dir", default="", help="Optional directory containing en_US-glados-high.onnx")
    ap.add_argument("--emit-rust", default="", help="Optional path to emit Rust embedded catalog table")
    args = ap.parse_args()

    out_dir = Path(args.out).expanduser()
    out_sounds = out_dir / "sounds"
    out_sounds.mkdir(parents=True, exist_ok=True)

    wiki_entries = json.loads(Path(args.wiki_index).read_text())
    by_file = {e["file"]: e for e in wiki_entries}

    # Build flat task list of Portal clips
    tasks: list[tuple[str, dict, str]] = []
    for cat, files in CURATED_PORTAL.items():
        for fn in files:
            entry = by_file[fn]
            stem = Path(fn).stem
            mp3_rel = f"sounds/{stem}.mp3"
            tasks.append((cat, entry, mp3_rel))

    with tempfile.TemporaryDirectory(prefix="srv-glados-build-") as td:
        tmp_dir = Path(td)
        portal_results: dict[str, list[dict]] = {cat: [] for cat in CURATED_PORTAL}
        durations: list[tuple[float, str, str]] = []

        with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
            futs = {
                pool.submit(download_and_master, entry, out_dir / mp3_rel, tmp_dir): (cat, entry, mp3_rel)
                for cat, entry, mp3_rel in tasks
            }
            for fut in concurrent.futures.as_completed(futs):
                cat, entry, mp3_rel = futs[fut]
                res = fut.result()
                if not res:
                    continue
                _, dur, digest = res
                durations.append((dur, mp3_rel, entry["text"]))
                portal_results[cat].append({
                    "file": mp3_rel,
                    "label": entry["text"],
                    "sha256": digest,
                    "duration_ms": int(round(dur * 1000)),
                    "source_url": entry["url"],
                    "source": entry["src"],
                })

        # Keep deterministic order matching CURATED_PORTAL
        for cat, files in CURATED_PORTAL.items():
            order = {f"sounds/{Path(fn).stem}.mp3": i for i, fn in enumerate(files)}
            portal_results[cat].sort(key=lambda x: order.get(x["file"], 999))

        custom_results: dict[str, list[dict]] = {}
        if args.onnx_dir:
            custom_results = synthesize_piper_lines(Path(args.onnx_dir), out_sounds, tmp_dir)

    categories: dict[str, dict] = {}
    total_clips = 0
    for cat in CURATED_PORTAL:
        merged = list(portal_results.get(cat, []))
        merged.extend(custom_results.get(cat, []))
        categories[cat] = {
            "sounds": [
                {
                    "file": s["file"],
                    "label": s["label"],
                    "sha256": s["sha256"],
                }
                for s in merged
            ]
        }
        total_clips += len(merged)

    # Also populate standard CESP `session.start` and `task.acknowledge` aliases for external CESP readers
    categories["session.start"] = {"sounds": list(categories["srv.boot"]["sounds"])}
    categories["task.acknowledge"] = {"sounds": list(categories["srv.session.spawn"]["sounds"])}

    manifest = {
        "cesp_version": "1.0",
        "name": "glados",
        "display_name": "GLaDOS · Aperture Science Core",
        "version": "2.0.0",
        "language": "en",
        "description": f"{total_clips} studio-mastered Portal 1/2/Co-op & Aperture SRV lines across 20 situations",
        "categories": categories,
    }
    (out_dir / "openpeon.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n")

    # Clean any stale old clips not referenced by manifest
    valid_files = {s["file"] for c in categories.values() for s in c["sounds"]}
    for p in out_sounds.iterdir():
        if p.is_file() and f"sounds/{p.name}" not in valid_files:
            p.unlink()

    if args.emit_rust:
        rust_lines = [
            "// @generated by scripts/build-glados-pack.py — DO NOT EDIT BY HAND.",
            "// Curated Aperture Science GLaDOS studio clip catalog (URLs + verified quotes across 20 SRV situations).",
            "",
            "pub struct ApertureClipSpec {",
            "    pub category: &'static str,",
            "    pub file: &'static str,",
            "    pub label: &'static str,",
            "    pub url: &'static str,",
            "}",
            "",
            "pub const APERTURE_GLADOS_CLIPS: &[ApertureClipSpec] = &[",
        ]
        for cat in CURATED_PORTAL:
            for item in portal_results[cat]:
                wav_rel = f"sounds/{Path(item['file']).stem}.wav"
                lbl = item["label"].replace("\\", "\\\\").replace('"', '\\"')
                url = item["source_url"].replace("\\", "\\\\").replace('"', '\\"')
                rust_lines.append(
                    f'    ApertureClipSpec {{ category: "{cat}", file: "{wav_rel}", label: "{lbl}", url: "{url}" }},'
                )
        rust_lines.append("];")
        rust_lines.append("")
        Path(args.emit_rust).write_text("\n".join(rust_lines))

    total_bytes = sum(p.stat().st_size for p in out_sounds.glob("*.mp3"))
    durations.sort(reverse=True)
    print(f"Built GLaDOS Aperture Core pack: {total_clips} clips across {len(CURATED_PORTAL)} situations, {total_bytes/1024/1024:.2f} MiB")
    print(f"  Portal studio clips: {sum(len(v) for v in portal_results.values())}")
    print(f"  Bespoke Piper clips: {sum(len(v) for v in custom_results.values())}")
    print("Top 5 longest clips:")
    for d, fn, txt in durations[:5]:
        print(f"  {d:5.2f}s | {fn:46s} | {txt}")


if __name__ == "__main__":
    main()
