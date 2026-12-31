#!/usr/bin/env python3
"""
Build & studio-master the Aperture Science GLaDOS Announcer Pack v3.0.0 for SRV.

Produces a CESP v1.0+ sound pack (`openpeon.json` + loudness-normalized mono MP3 clips
with zero leading/trailing dead air) across 21 situational SRV announcer categories:
  - ~392 iconic, zero-filler Ellen McLain studio clips (Portal 1, Portal 2, Co-op, Valve)
    sourced from The Portal Wiki (`i1.theportalwiki.net`)
  - +30 bespoke SRV-tailored GLaDOS lines (preserved from existing `sounds/srv_*.mp3`
    or synthesized offline via `en_US-glados-high.onnx`)

Usage:
  python3 scripts/build-glados-pack.py \
      --out ~/.config/srv/sound-packs/glados \
      --wiki-index /path/to/portal_wiki_lines.json \
      --emit-rust desktop/src/glados_catalog.rs
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import re
import subprocess
import sys
import tempfile
import unicodedata
import urllib.request
import wave
from pathlib import Path

PACK_VERSION = "3.0.0"

# 21 situational SRV categories -> authentic Ellen McLain filenames (from Portal Wiki).
# Zero dry fillers ("Your pick.", "Well done.", "Congratulations.") — every line has
# real Aperture Science personality, sarcasm, or iconic Portal comedy.
CURATED_PORTAL: dict[str, list[str]] = {
    "srv.boot": [
        "GLaDOS_00_part1_entry-1.wav",
        "GLaDOS_00_part1_entry-2.wav",
        "GLaDOS_00_part1_entry-3.wav",
        "GLaDOS_00_part1_entry-4.wav",
        "GLaDOS_chellgladoswakeup04.wav",
        "GLaDOS_chellgladoswakeup05.wav",
        "GLaDOS_chellgladoswakeup06.wav",
        "GLaDOS_wakeup_outro01.wav",
        "GLaDOS_sp_laser_redirect_intro_entry01.wav",
        "GLaDOS_sp_a2_intro1_found07.wav",
        "GLaDOS_fgbturrets01.wav",
        "GLaDOS_dlc1_mp_coop_separation_1_intro03.wav",
        "GLaDOS_Dota_2_glados_prelim_05.wav",
        "GLaDOS_Dota_2_glados_prelim_11.wav",
        "GLaDOS_mp_coop_startend02.wav",
        "GLaDOS_mp_hub_return03a.wav",
    ],
    "srv.boot.night": [
        "GLaDOS_Dota_2_Etc_04.wav",
        "GLaDOS_Dota_2_glados_prelim_02.wav",
        "GLaDOS_Dota_2_glados_prelim_08.wav",
        "GLaDOS_sp_incinerator_01_11.wav",
        "GLaDOS_jailbreak12.wav",
        "GLaDOS_08_part1_entry-1.wav",
        "GLaDOS_08_part1_entry-2.wav",
        "GLaDOS_sp_a2_intro1_found08.wav",
        "GLaDOS_potatos_lonely02.wav",
        "GLaDOS_Dota_2_glados_prelim_09.wav",
    ],
    "srv.idle.return": [
        "GLaDOS_Dota_2_Respawn_02.wav",
        "GLaDOS_Dota_2_Respawn_03.wav",
        "GLaDOS_Dota_2_Respawn_08.wav",
        "GLaDOS_Dota_2_Respawn_10.wav",
        "GLaDOS_Dota_2_Respawn_11.wav",
        "GLaDOS_mp_hubreturn01.wav",
        "GLaDOS_mp_hubreturn05.wav",
        "GLaDOS_mp_hub_return04a.wav",
        "GLaDOS_potatos_a3_reunion_wakeupa01.wav",
        "GLaDOS_potatos_a3_wakeupb03.wav",
        "GLaDOS_potatos_sp_a4_finale01_cameback01.wav",
        "GLaDOS_potatos_sp_a3_transition_lonely01.wav",
        "GLaDOS_mp_coop_callibrationcomplete01.wav",
        "GLaDOS_mp_subterfuge30.wav",
    ],
    "srv.session.spawn": [
        "GLaDOS_Dota_2_begin_04.wav",
        "GLaDOS_Dota_2_begin_05.wav",
        "GLaDOS_Dota_2_begin_06.wav",
        "GLaDOS_Dota_2_begin_07.wav",
        "GLaDOS_Dota_2_begin_11.wav",
        "GLaDOS_Dota_2_begin_12.wav",
        "Glados_Dota_2_gamemode_12.wav",
        "Glados_Dota_2_gamemode_14.wav",
        "Glados_Dota_2_gamemode_16.wav",
        "GLaDOS_Dota_2_Followup_091.wav",
        "GLaDOS_botcoop_artifactone_hub08.wav",
        "GLaDOS_05_part1_entry-1.wav",
        "GLaDOS_sp_laser_redirect_intro_entry03.wav",
        "GLaDOS_turret_intro01.wav",
        "GLaDOS_a2_triple_laser01.wav",
        "GLaDOS_mp_coop_tbeam_maze01.wav",
        "GLaDOS_mp_coop_teambtsstart02.wav",
        "GLaDOS_prehub34.wav",
    ],
    "srv.fleet.launch": [
        "GLaDOS_coop_vault_intro02.wav",
        "GLaDOS_botcoop_intro02.wav",
        "GLaDOS_coop_hub_track14.wav",
        "GLaDOS_coop_test_chamber_both07.wav",
        "GLaDOS_mp_subterfuge39.wav",
        "GLaDOS_Dota_2_Followup_030.wav",
        "GLaDOS_Dota_2_Followup_035.wav",
        "GLaDOS_Dota_2_Kill_Message_24.wav",
        "GLaDOS_Dota_2_Followup_099.wav",
        "GLaDOS_mp_coop_laser_crusher01.wav",
        "GLaDOS_botcoop_competition01.wav",
        "GLaDOS_mp_coop_infinifling_trainend03.wav",
        "GLaDOS_dlc1_mp_coop_finalgantry_morale01.wav",
        "GLaDOS_multiple_spheres01.wav",
    ],
    "srv.done.quick": [
        "GLaDOS_mp_coop_catapult_1end01.wav",
        "GLaDOS_dlc1_leaderboard17.wav",
        "GLaDOS_dlc1_leaderboard23.wav",
        "GLaDOS_Dota_2_Followup_047.wav",
        "GLaDOS_Dota_2_Followup_051.wav",
        "GLaDOS_Dota_2_Followup_060.wav",
        "GLaDOS_mp_coop_fanend03.wav",
        "GLaDOS_Dota_2_Followup_042.wav",
        "GLaDOS_Dota_2_Followup_043.wav",
        "GLaDOS_potatos_sp_a3_00_fall20.wav",
        "GLaDOS_escape_02_spheredestroy4-06.wav",
        "GLaDOS_Dota_2_Followup_055.wav",
        "GLaDOS_Dota_2_Followup_089.wav",
        "GLaDOS_mp_coop_wall_5end02.wav",
        "GLaDOS_taunt_small_wave_portalgun03.wav",
        "GLaDOS_mp_coop_fling_3end03.wav",
        "GLaDOS_dlc1_mp_coop_catapult_catch_outro02.wav",
        "GLaDOS_sp_a2_laser_intro_ending02.wav",
        "GLaDOS_Dota_2_Followup_028.wav",
        "GLaDOS_mp_coop_fanend01.wav",
    ],
    "task.complete": [
        "GLaDOS_sp_laser_powered_lift_completion02.wav",
        "GLaDOS_03_part1_success-1.wav",
        "GLaDOS_testchambermisc19.wav",
        "GLaDOS_mp_coop_fling_1end03.wav",
        "GLaDOS_sp_catapult_fling_sphere_peek_completion01.wav",
        "GLaDOS_13_part1_euthanized-1.wav",
        "GLaDOS_11_part1_success-1.wav",
        "GLaDOS_01_part2_success-1.wav",
        "GLaDOS_02_part2_success-2.wav",
        "GLaDOS_05_part1_success-1.wav",
        "GLaDOS_06_part1_success_1-1.wav",
        "GLaDOS_06_part1_success_2-1.wav",
        "GLaDOS_09_part1_success-1.wav",
        "GLaDOS_15_part1_into_the_fire-1.wav",
        "GLaDOS_15_part1_Partyspeech-3.wav",
        "GLaDOS_escape_00_part1_nag15-1.wav",
        "GLaDOS_escape_00_part1_nag16-1.wav",
        "GLaDOS_sp_laser_redirect_intro_completion01.wav",
        "GLaDOS_prehub14.wav",
        "GLaDOS_prehub32.wav",
        "GLaDOS_prehub35.wav",
        "GLaDOS_prehub56.wav",
        "GLaDOS_mp_coop_wall_block03.wav",
        "GLaDOS_mp_coop_turret_ball02.wav",
        "GLaDOS_mp_coop_doors05_alt.wav",
        "GLaDOS_mp_coop_confidenceoff01.wav",
        "GLaDOS_dlc1_leaderboard01.wav",
        "GLaDOS_Dota_2_Followup_032.wav",
        "GLaDOS_Dota_2_Followup_034.wav",
        "GLaDOS_Dota_2_Followup_044.wav",
        "GLaDOS_Dota_2_Followup_045.wav",
        "GLaDOS_Dota_2_Followup_046.wav",
        "GLaDOS_Dota_2_Followup_050.wav",
        "GLaDOS_Dota_2_Followup_102.wav",
        "GLaDOS_Dota_2_Followup_103.wav",
        "GLaDOS_Dota_2_Followup_105.wav",
    ],
    "srv.done.marathon": [
        "GLaDOS_prehub55.wav",
        "GLaDOS_04_part1_success-1.wav",
        "GLaDOS_09_part1_entry-2.wav",
        "GLaDOS_10_part1_entry-2.wav",
        "GLaDOS_10_part1_entry-3.wav",
        "GLaDOS_15_part1_into_the_fire-4.wav",
        "GLaDOS_escape_02_entry-00.wav",
        "GLaDOS_dlc1_leaderboard16.wav",
        "GLaDOS_dlc1_leaderboard19.wav",
        "GLaDOS_dlc1_leaderboard22.wav",
        "GLaDOS_mp_coop_fling_crushersend01.wav",
        "GLaDOS_mp_coop_radarroomend.wav",
        "GLaDOS_sp_laser_over_goo_completion01.wav",
        "GLaDOS_coop_test_chamber_both08.wav",
        "GLaDOS_Dota_2_Followup_039.wav",
        "GLaDOS_Dota_2_Followup_040.wav",
        "GLaDOS_dlc1_mp_coop_bridge_catch_outrob01.wav",
        "GLaDOS_coop_privatetalk_both01.wav",
    ],
    "srv.done.streak": [
        "GLaDOS_dlc1_leaderboard08.wav",
        "GLaDOS_dlc1_leaderboard11.wav",
        "GLaDOS_dlc1_leaderboard20.wav",
        "GLaDOS_Dota_2_Followup_053.wav",
        "GLaDOS_Dota_2_Followup_054.wav",
        "GLaDOS_Dota_2_Followup_041.wav",
        "GLaDOS_Dota_2_Followup_037.wav",
        "GLaDOS_Dota_2_Kill_Message_06.wav",
        "GLaDOS_Dota_2_Kill_Message_11.wav",
        "GLaDOS_Dota_2_Kill_Message_19.wav",
        "GLaDOS_mp_coop_paint_come_along11.wav",
        "GLaDOS_coop_test_chamber_oneplayer37.wav",
        "GLaDOS_sp_a2_laser_over_goo_intro01.wav",
        "GLaDOS_mp_coop_infinifling_trainend04.wav",
        "GLaDOS_mp_coop_tbeam_redirect01a.wav",
        "GLaDOS_Dota_2_Followup_061.wav",
    ],
    "input.required": [
        "GLaDOS_sp_bridge_intro_completion02.wav",
        "GLaDOS_sp_bridge_intro_completion03.wav",
        "GLaDOS_testchambermisc15.wav",
        "GLaDOS_lift_interlude01.wav",
        "GLaDOS_taunt_small_wave02.wav",
        "GLaDOS_taunt_small_wave_portalgun01.wav",
        "GLaDOS_coop_vault_interruption04.wav",
        "GLaDOS_escape_02_miscbabble-18.wav",
        "GLaDOS_Dota_2_Followup_066.wav",
        "GLaDOS_Dota_2_Followup_100.wav",
        "GLaDOS_Dota_2_Followup_079.wav",
        "GLaDOS_Dota_2_Followup_077.wav",
        "GLaDOS_Dota_2_Etc_07.wav",
        "GLaDOS_Dota_2_Etc_08.wav",
        "Glados_Dota_2_gamemode_02.wav",
        "GLaDOS_gladosbattle_pre13.wav",
        "GLaDOS_prehub48.wav",
        "GLaDOS_sp_a2_fizzler_intro06.wav",
        "GLaDOS_potatos_sp_a3_end_see_paradox_poster01.wav",
        "GLaDOS_potatos_sp_a4_intro_paradox04.wav",
        "GLaDOS_potatos_sp_a4_intro_paradox07.wav",
        "GLaDOS_potatos_sp_a4_finale2_itsatrap01.wav",
        "GLaDOS_escape_02_spherenag1-03.wav",
        "GLaDOS_escape_02_spherenag1-05.wav",
        "GLaDOS_escape_02_spherenag1-14.wav",
        "GLaDOS_sp_a2_dilemma01.wav",
        "GLaDOS_mp_credits01.wav",
        "GLaDOS_potatos_caroline_ohmygod08.wav",
    ],
    "srv.approval": [
        "GLaDOS_gladosbattle_xfer11.wav",
        "GLaDOS_gladosbattle_xfer16.wav",
        "GLaDOS_potatos_sp_a4_finale4_buttonnags01.wav",
        "GLaDOS_potatos_sp_a4_finale4_buttonnags09.wav",
        "GLaDOS_potatos_sp_a4_finale4_buttonnags10.wav",
        "GLaDOS_faithplategarbage06.wav",
        "GLaDOS_Dota_2_Followup_073.wav",
        "GLaDOS_Dota_2_Followup_075.wav",
        "GLaDOS_Dota_2_Followup_101.wav",
        "GLaDOS_Dota_2_Followup_065.wav",
        "GLaDOS_Dota_2_Followup_072.wav",
        "GLaDOS_prehub47.wav",
        "GLaDOS_escape_02_spherenag1-01.wav",
        "GLaDOS_escape_02_spherenag1-02.wav",
        "GLaDOS_escape_02_spherenag1-08.wav",
        "GLaDOS_escape_02_spherenag1-09.wav",
        "GLaDOS_01_part1_get_portal_gun-5.wav",
        "GLaDOS_potatos_arttherapysupertests09.wav",
    ],
    "srv.waiting.nudge": [
        "GLaDOS_post_escape_bridge_07.wav",
        "GLaDOS_post_escape_bridge_08.wav",
        "GLaDOS_escape_02_spherenag1-15.wav",
        "GLaDOS_escape_02_miscbabble-06.wav",
        "GLaDOS_testchambermisc16.wav",
        "GLaDOS_Dota_2_Followup_094.wav",
        "GLaDOS_Dota_2_drafting_25.wav",
        "GLaDOS_Dota_2_drafting_27.wav",
        "GLaDOS_Dota_2_Etc_01.wav",
        "GLaDOS_mp_coop_come_along06.wav",
        "GLaDOS_mp_coop_confidencenotslow01.wav",
        "GLaDOS_dlc1_mp_coop_2paints_1bridge_outrob01.wav",
        "GLaDOS_potatos_sp_a4_laser_platform_start01.wav",
        "GLaDOS_mp_coop_humanresourcedeath01.wav",
        "GLaDOS_mp_credits38.wav",
        "GLaDOS_mp_credits40.wav",
        "GLaDOS_mp_credits39.wav",
        "GLaDOS_mp_credits09.wav",
    ],
    "resource.limit": [
        "GLaDOS_potatos_longfall_speech03.wav",
        "GLaDOS_potatos_meetup08.wav",
        "GLaDOS_potatos_sp_a3_speed_ramp_wakeup01.wav",
        "GLaDOS_potatos_meetup06.wav",
        "GLaDOS_11_part1_entry-1.wav",
        "GLaDOS_mp_coop_tbeam_end13.wav",
        "GLaDOS_dlc1_mp_coop_portal_bts_enterbreaker01.wav",
        "GLaDOS_sp_catapult_fling_sphere_peek_failurethree01.wav",
        "GLaDOS_Dota_2_Respawn_04.wav",
        "GLaDOS_potatos_sp_a3_end_peptalk05.wav",
        "GLaDOS_escape_02_spheredestroy1-ancillary1.wav",
        "GLaDOS_sp_catapult_fling_sphere_peek_failuretwo01.wav",
    ],
    "task.error": [
        "GLaDOS_05_part1_nag1-1.wav",
        "GLaDOS_escape_02_spheredrop1-01.wav",
        "GLaDOS_sp_catapult_fling_sphere_peek_failureone02.wav",
        "GLaDOS_mp_death18.wav",
        "GLaDOS_mp_death19.wav",
        "GLaDOS_mp_death06.wav",
        "GLaDOS_mp_coop_wall_blockdeath01.wav",
        "GLaDOS_mp_coop_humanresourcedeath02.wav",
        "GLaDOS_mp_coop_paint_longjump_intro73.wav",
        "GLaDOS_mp_coop_paint_longjump_intro74.wav",
        "GLaDOS_dlc1_mp_coop_art_death_acid01.wav",
        "GLaDOS_dlc1_mp_coop_art_death_acid05.wav",
        "GLaDOS_dlc1_mp_coop_art_death_generic11.wav",
        "GLaDOS_dlc1_mp_coop_art_death_generic12.wav",
        "GLaDOS_potatos_sp_a4_intro_outro02.wav",
        "GLaDOS_potatos_sp_a4_intro_uhoh03.wav",
        "GLaDOS_dlc1_mp_coop_portal_bts_inoffice13.wav",
        "GLaDOS_07_part1_trapped-1.wav",
        "GLaDOS_sp_a2_turret_blocker_future_starter01.wav",
        "GLaDOS_taunt_robot_arm_ripple01.wav",
        "GLaDOS_coop_hub_track04.wav",
        "GLaDOS_Dota_2_Followup_002.wav",
        "GLaDOS_Dota_2_Followup_003.wav",
        "GLaDOS_Dota_2_Followup_005.wav",
        "GLaDOS_Dota_2_Followup_007.wav",
        "GLaDOS_Dota_2_Followup_078.wav",
        "GLaDOS_Dota_2_Followup_017.wav",
        "GLaDOS_Dota_2_Followup_019.wav",
        "GLaDOS_escape_02_spheredestroy1-03.wav",
        "GLaDOS_fgbrvtrap02.wav",
    ],
    "srv.error.streak": [
        "GLaDOS_05_part1_nag2-1.wav",
        "GLaDOS_05_part1_nag3-1.wav",
        "GLaDOS_05_part1_nag4-1.wav",
        "GLaDOS_05_part1_nag5-1.wav",
        "GLaDOS_escape_02_spheredestroy3-06.wav",
        "GLaDOS_escape_02_spheredestroy4-11.wav",
        "GLaDOS_potatos_fgb_defiance16.wav",
        "GLaDOS_potatos_sp_a4_finale01_cameback02.wav",
        "GLaDOS_mp_coop_humanresourcedeath03.wav",
        "GLaDOS_mp_death05.wav",
        "GLaDOS_mp_death08.wav",
        "GLaDOS_mp_credits58.wav",
        "GLaDOS_dlc1_leaderboard09.wav",
        "GLaDOS_dlc1_leaderboard13.wav",
        "GLaDOS_Dota_2_Followup_008.wav",
        "GLaDOS_Dota_2_Followup_010.wav",
        "GLaDOS_Dota_2_Followup_018.wav",
        "GLaDOS_Dota_2_Followup_020.wav",
        "GLaDOS_Dota_2_Followup_021.wav",
        "GLaDOS_Dota_2_Followup_023.wav",
        "GLaDOS_Dota_2_Followup_068.wav",
        "GLaDOS_mp_subterfuge_misc05.wav",
    ],
    "srv.session.exited": [
        "GLaDOS_generic_security_camera_destroyed-5.wav",
        "GLaDOS_Dota_2_Exit_Game.wav",
        "GLaDOS_epilogue28.wav",
        "GLaDOS_08_part1_success-2.wav",
        "GLaDOS_coop_teamwork_exercise_alt12.wav",
        "GLaDOS_coop_teamwork_exercise_alt13.wav",
        "GLaDOS_fgb_trap03.wav",
        "GLaDOS_escape_02_miscbabble-20.wav",
        "GLaDOS_escape_02_spheredestroy4-08.wav",
        "GLaDOS_escape_02_spheredestroy4-10.wav",
        "GLaDOS_jailbreak05.wav",
        "GLaDOS_mp_coop_fling_crushersend03.wav",
        "GLaDOS_Dota_2_Followup_006.wav",
        "GLaDOS_generic_crate_lost-1.wav",
    ],
    "srv.node.offline": [
        "GLaDOS_escape_02_spheredestroy1-07.wav",
        "GLaDOS_escape_02_spheredestroy4-03.wav",
        "GLaDOS_potatos_sp_a4_finale3_tbeam09.wav",
        "GLaDOS_sp_a2_pit_flings01.wav",
        "GLaDOS_anti_taunt05.wav",
        "GLaDOS_jailbreak10.wav",
        "GLaDOS_sp_trust_fling_sphereinterrupt01.wav",
        "GLaDOS_dlc1_mp_coop_2paints_1bridge_outro03.wav",
        "GLaDOS_mp_coop_paint_longjump_intro64.wav",
        "GLaDOS_potatos_sp_a4_laser_platform_destruct01.wav",
    ],
    "srv.node.online": [
        "GLaDOS_a2_triple_laser02.wav",
        "GLaDOS_sp_laser_redirect_intro_entry02.wav",
        "GLaDOS_mp_coop_tbeam_end10.wav",
        "GLaDOS_mp_coop_tbeam_end09.wav",
        "GLaDOS_dlc1_mp_coop_bridge_catch_introb01.wav",
        "GLaDOS_dlc1_mp_coop_portal_bts_entertest01.wav",
        "GLaDOS_dlc1_mp_coop_portal_bts_entertest02.wav",
        "GLaDOS_potatos_sp_a3_00_fall12.wav",
        "GLaDOS_gladosbattle_xfer04.wav",
        "GLaDOS_epilogue03.wav",
    ],
    "user.spam": [
        "GLaDOS_coop_hub_track09.wav",
        "GLaDOS_anti_taunt15.wav",
        "GLaDOS_mp_subterfuge17.wav",
        "GLaDOS_mp_coop_tbeam_catch_grind_1taunt01.wav",
        "GLaDOS_mp_coop_tbeam_catch_grind_1taunt04.wav",
        "GLaDOS_fgb_trap08.wav",
        "GLaDOS_taunt_somersault01.wav",
        "GLaDOS_taunt_big_wave06.wav",
        "GLaDOS_taunt_laugh01.wav",
        "GLaDOS_taunt_robot_arm_ripple03.wav",
        "GLaDOS_taunt_robot_arm_ripple05.wav",
        "GLaDOS_taunt_rockpaperscissors01.wav",
        "GLaDOS_taunt_small_wave01.wav",
        "GLaDOS_taunt_teamtease01.wav",
        "GLaDOS_taunt_trickfire_handstand01.wav",
        "GLaDOS_taunt_trickfire_handstand02.wav",
        "GLaDOS_anti_taunt14.wav",
        "GLaDOS_mp_credits69.wav",
    ],
    "srv.update.ready": [
        "GLaDOS_potatos_sp_a4_finale4_corenags15.wav",
        "GLaDOS_mp_coop_paint_come_along02.wav",
        "GLaDOS_testchambermisc34.wav",
        "GLaDOS_potatos_sp_a4_finale4_plugmein03.wav",
        "GLaDOS_potatos_sp_a4_finale4_plugmein01.wav",
        "GLaDOS_potatos_sp_a4_finale4_corenags09.wav",
        "GLaDOS_07_part1_get_device_component-1.wav",
        "GLaDOS_a2_triple_laser03.wav",
        "GLaDOS_escape_02_entry-04.wav",
        "GLaDOS_testchambermisc33.wav",
    ],
    # Wildcard pool mixed across active cues via pooled shuffle-bags so every
    # notification stays fresh, surprising, and unmistakably GLaDOS.
    "srv.sarcasm": [
        "GLaDOS_escape_01_part1_nag01-1.wav",
        "GLaDOS_02_part2_success-1.wav",
        "GLaDOS_07_part1_entry-3.wav",
        "GLaDOS_07_part1_get_device_component-3.wav",
        "GLaDOS_10_part1_success-1.wav",
        "GLaDOS_13_part1_middle-2.wav",
        "GLaDOS_13_part1_middle-2b-2.wav",
        "GLaDOS_14_part1_entry-2.wav",
        "GLaDOS_15_part1_into_the_fire-2.wav",
        "GLaDOS_escape_00_part1_nag17-1.wav",
        "GLaDOS_escape_01_part1_nag10-1.wav",
        "GLaDOS_escape_00_part2_nag02-1.wav",
        "GLaDOS_escape_02_entry-01.wav",
        "GLaDOS_escape_02_spheredestroy1-05.wav",
        "GLaDOS_escape_02_spheredestroy1-06.wav",
        "GLaDOS_escape_02_miscbabble-25.wav",
        "GLaDOS_escape_02_miscbabble-27.wav",
        "GLaDOS_escape_02_miscbabble-11.wav",
        "GLaDOS_escape_02_miscbabble-12.wav",
        "GLaDOS_escape_02_spheredestroy3-04.wav",
        "GLaDOS_escape_02_spheredestroy3-05.wav",
        "GLaDOS_escape_02_spheredestroy3-07.wav",
        "GLaDOS_sp_laser_redirect_intro_completion03.wav",
        "GLaDOS_sp_paint_jump_wall_jumps01.wav",
        "GLaDOS_sp_a2_pit_flings_future_starter02.wav",
        "GLaDOS_sp_a2_bridge_intro04.wav",
        "GLaDOS_testchambermisc39.wav",
        "GLaDOS_sp_a2_column_blocker05.wav",
        "GLaDOS_fgb_trap02.wav",
        "GLaDOS_potatos_cave_deathspeech_reactions03.wav",
        "GLaDOS_potatos_cave_deathspeech_reactions10.wav",
        "GLaDOS_potatos_sp_a3_end_peptalk07.wav",
        "GLaDOS_potatos_sp_a4_finale3_tbeam05.wav",
        "GLaDOS_epilogue20.wav",
        "GLaDOS_mp_coop_paint_redirect07.wav",
        "GLaDOS_mp_coop_paint_redirect08.wav",
        "GLaDOS_mp_credits28.wav",
        "GLaDOS_mp_credits34.wav",
        "GLaDOS_mp_credits55.wav",
        "GLaDOS_mp_credits56.wav",
        "GLaDOS_mp_credits63.wav",
        "GLaDOS_mp_credits67.wav",
        "GLaDOS_mp_credits47.wav",
        "GLaDOS_mp_credits04.wav",
        "GLaDOS_dlc1_mp_coop_paint_rat_maze_intro03.wav",
        "GLaDOS_dlc1_mp_coop_portal_bts_inoffice08.wav",
        "GLaDOS_testchambermisc02.wav",
        "GLaDOS_sp_laserfield_intro01.wav",
        "GLaDOS_Dota_2_Followup_084.wav",
        "GLaDOS_mp_coop_catapult_201.wav",
    ],
}

# Bespoke SRV-specific GLaDOS lines synthesized via en_US-glados-high.onnx
# (automatically preserved when `sounds/<slug>.mp3` already exists on disk).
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


def probe_duration(path: Path) -> float:
    out = subprocess.check_output(
        [
            "ffprobe", "-v", "error",
            "-show_entries", "format=duration",
            "-of", "default=noprint_wrappers=1:nokey=1",
            str(path),
        ],
        text=True,
    ).strip()
    return float(out) if out else 0.0


def master_to_mp3(src: Path, dst: Path, is_piper: bool = False) -> float:
    """Trim leading/trailing silence, normalize to -14 LUFS, and encode crisp 64kbps mono MP3."""
    af_parts = [
        "silenceremove=start_periods=1:start_duration=0:start_threshold=-45dB:detection=peak",
        "areverse",
        "silenceremove=start_periods=1:start_duration=0:start_threshold=-45dB:detection=peak",
        "areverse",
    ]
    if is_piper:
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
            "-codec:a", "libmp3lame", "-b:a", "64k",
            str(dst),
        ],
        check=True,
    )
    return probe_duration(dst)


def download_and_master(entry: dict, dst_mp3: Path, tmp_dir: Path, reuse_existing: bool) -> tuple[str, float, str] | None:
    if reuse_existing and dst_mp3.is_file() and dst_mp3.stat().st_size > 1024:
        try:
            dur = probe_duration(dst_mp3)
            if dur > 0.15:
                return entry["file"], dur, sha256_file(dst_mp3)
        except Exception:
            pass

    wav_tmp = tmp_dir / entry["file"]
    for attempt in range(3):
        try:
            req = urllib.request.Request(entry["url"], headers={"User-Agent": "SRV-Aperture-Builder/3.0"})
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


def collect_or_synthesize_custom_lines(onnx_dir: Path | None, out_sounds: Path, tmp_dir: Path) -> dict[str, list[dict]]:
    results: dict[str, list[dict]] = {}
    missing: list[tuple[str, str, str]] = []

    for cat, items in CUSTOM_SRV_LINES.items():
        for slug, text in items:
            mp3_rel = f"sounds/{slug}.mp3"
            mp3_dst = out_sounds.parent / mp3_rel
            if mp3_dst.is_file() and mp3_dst.stat().st_size > 1024:
                dur = probe_duration(mp3_dst)
                results.setdefault(cat, []).append({
                    "file": mp3_rel,
                    "label": text,
                    "sha256": sha256_file(mp3_dst),
                    "duration_ms": int(round(dur * 1000)),
                    "source": "aperture-synth",
                })
            else:
                missing.append((cat, slug, text))

    if not missing or onnx_dir is None:
        return results

    model_path = onnx_dir / "en_US-glados-high.onnx"
    cfg_path = onnx_dir / "en_US-glados-high.onnx.json"
    if not model_path.is_file() or not cfg_path.is_file():
        print(f"Piper ONNX model not found; skipped {len(missing)} missing custom SRV lines.", file=sys.stderr)
        return results

    import numpy as np
    import onnxruntime as ort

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

    for cat, slug, text in missing:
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
        results.setdefault(cat, []).append({
            "file": mp3_rel,
            "label": text,
            "sha256": sha256_file(mp3_dst),
            "duration_ms": int(round(dur * 1000)),
            "source": "aperture-synth",
        })
    return results


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True, help="Output sound pack directory")
    ap.add_argument("--wiki-index", required=True, help="Scraped Portal Wiki lines JSON")
    ap.add_argument("--onnx-dir", default="", help="Optional directory containing en_US-glados-high.onnx")
    ap.add_argument("--emit-rust", default="", help="Optional path to emit Rust embedded catalog table")
    ap.add_argument("--force-remaster", action="store_true", help="Re-download & re-encode existing MP3 files")
    args = ap.parse_args()

    out_dir = Path(args.out).expanduser()
    out_sounds = out_dir / "sounds"
    out_sounds.mkdir(parents=True, exist_ok=True)

    wiki_entries = json.loads(Path(args.wiki_index).read_text())
    by_file = {e["file"]: e for e in wiki_entries}

    # Validate zero duplicate files across CURATED_PORTAL and every file present in wiki index
    seen_files: set[str] = set()
    tasks: list[tuple[str, dict, str]] = []
    for cat, files in CURATED_PORTAL.items():
        for fn in files:
            if fn in seen_files:
                raise SystemExit(f"Duplicate clip across categories: {fn}")
            if fn not in by_file:
                raise SystemExit(f"Missing clip in wiki index: {fn}")
            seen_files.add(fn)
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
                pool.submit(
                    download_and_master,
                    entry,
                    out_dir / mp3_rel,
                    tmp_dir,
                    not args.force_remaster,
                ): (cat, entry, mp3_rel)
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

        onnx_path = Path(args.onnx_dir) if args.onnx_dir else None
        custom_results = collect_or_synthesize_custom_lines(onnx_path, out_sounds, tmp_dir)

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
        "version": PACK_VERSION,
        "language": "en",
        "description": f"{total_clips} studio-mastered Portal 1/2/Co-op & Aperture SRV lines across {len(CURATED_PORTAL)} pools",
        "categories": categories,
    }
    (out_dir / "openpeon.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n")

    # Clean any stale old clips not referenced by manifest
    valid_files = {s["file"] for c in categories.values() for s in c["sounds"]}
    removed = 0
    for p in out_sounds.iterdir():
        if p.is_file() and f"sounds/{p.name}" not in valid_files:
            p.unlink()
            removed += 1

    if args.emit_rust:
        rust_lines = [
            "// @generated by scripts/build-glados-pack.py — DO NOT EDIT BY HAND.",
            "// Curated Aperture Science GLaDOS studio clip catalog (URLs + verified quotes across 21 SRV pools).",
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
    print(f"Built GLaDOS Aperture Core v{PACK_VERSION}: {total_clips} clips across {len(CURATED_PORTAL)} pools, {total_bytes/1024/1024:.2f} MiB (removed {removed} old filler clips)")
    print(f"  Portal studio clips: {sum(len(v) for v in portal_results.values())}")
    print(f"  Bespoke Aperture clips: {sum(len(v) for v in custom_results.values())}")
    print("Category counts:")
    for cat in CURATED_PORTAL:
        print(f"  {cat:22s}: {len(categories[cat]['sounds'])}")


if __name__ == "__main__":
    main()
