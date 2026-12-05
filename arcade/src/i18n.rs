//! Zero-cost bilingual RU + EN localization layer for SRV Arcade.

use crate::engine::GameMeta;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Lang {
    #[default]
    Ru,
    En,
}

impl Lang {
    pub fn toggle(self) -> Self {
        match self {
            Lang::Ru => Lang::En,
            Lang::En => Lang::Ru,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::Ru => "ru",
            Lang::En => "en",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Lang::Ru => "RU",
            Lang::En => "EN",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("en") {
            Lang::En
        } else {
            Lang::Ru
        }
    }
}

#[inline]
pub const fn tr(lang: Lang, ru: &'static str, en: &'static str) -> &'static str {
    match lang {
        Lang::Ru => ru,
        Lang::En => en,
    }
}

pub struct GameMetaEn {
    pub badge: &'static str,
    pub short_hook: &'static str,
    pub long_desc: &'static [&'static str],
    pub controls: &'static [(&'static str, &'static str)],
}

pub fn game_meta_en(slug: &str) -> Option<GameMetaEn> {
    Some(match slug {
        "cyber-runner" => GameMetaEn {
            badge: "RUNNER",
            short_hook: "Neon skyway sprint, double-jump and plasma dash",
            long_desc: &[
                "High-speed sprint across a nocturnal 3D ASCII skyline with 3 lives and crisp telegraphs.",
                "Vault crimson spikes with double-jump, slide under spotlight drones, and shatter barriers with plasma dash.",
                "Chain golden shards to push your combo multiplier and survive the interceptor boss."
            ],
            controls: &[("Space / Up", "Double Jump"), ("Right", "Plasma Dash"), ("Down", "Slide"), ("R", "Restart")],
        },
        "katana-zero" => GameMetaEn {
            badge: "RONIN",
            short_hook: "Isometric Ronin katana slash, bullet deflect & Chronos slow-mo",
            long_desc: &[
                "Flagship 3D ASCII Ronin showcase set in a moonlit temple courtyard with warm glowing gothic windows.",
                "Slow time [X] to read golden bullet arcs, deflect shots back with a razor katana slash [Space], and watch sparks scatter across cast floor shadows.",
                "Chain dashes and deflections to climb from rank D to S+ with dynamic combat camera zoom."
            ],
            controls: &[("Space / Click", "Katana Slash"), ("WASD / Arrows", "Move & Jump"), ("X / C", "Chronos Slow-Mo"), ("Wheel", "Camera Zoom")],
        },
        "geometry-dash" => GameMetaEn {
            badge: "RHYTHM",
            short_hook: "Beat-synced 3D ASCII corridor with rotating cube & ship modes",
            long_desc: &[
                "Precision rhythm runner inside a pulsing 3D ASCII tunnel with beat-lit obstacles.",
                "Tap [Space] to vault spikes, flip gravity portals, and pilot the volumetric wave ship.",
                "Instant zero-delay restarts keep flow unbroken."
            ],
            controls: &[("Space / Up / Click", "Jump / Fly"), ("R", "Restart")],
        },
        "space-blaster" => GameMetaEn {
            badge: "SHMUP",
            short_hook: "3D starfighter barrage, laser trails & dreadnought bosses",
            long_desc: &[
                "Arcade vertical space shooter with volumetric ASCII starfighters, glowing laser beams, and 3D explosion debris.",
                "Weave through glowing plasma patterns, collect wingman powerups, and trigger Nova bombs [X].",
                "Defeat multi-phase dreadnought bosses across escalating sectors."
            ],
            controls: &[("WASD / Arrows", "Pilot"), ("Space", "Fire"), ("X / E", "Nova Bomb"), ("R", "Restart")],
        },
        "vampire-shell" => GameMetaEn {
            badge: "SURVIVOR",
            short_hook: "Isometric horde survival with orbital blades & dynamic zoom",
            long_desc: &[
                "Auto-casting roguelite arena surrounded by glowing obelisks and encroaching 3D ASCII swarms.",
                "Collect glowing XP shards to evolve orbital katana rings, lightning arcs, and fire trails.",
                "Camera smoothly zooms out as the horde grows into hundreds of lit silhouettes."
            ],
            controls: &[("WASD / Arrows", "Move"), ("1-3 / Click", "Pick Upgrade"), ("Space", "Dash"), ("R", "Restart")],
        },
        "typerunner-kinetic" => GameMetaEn {
            badge: "POLARITY",
            short_hook: "Twin-polarity 3D rail shooter — absorb matching energy",
            long_desc: &[
                "Ikaruga-inspired magnetic corridor where switching polarity [X/Space] lets you absorb matching bullets for charge.",
                "Fire opposite-polarity bursts for 2x damage and unleash homing polarity beams.",
                "Master risk-reward color flips across dense wave formations."
            ],
            controls: &[("WASD / Arrows", "Steer"), ("Space / X", "Flip Polarity"), ("Z / E", "Burst"), ("R", "Restart")],
        },
        "sigkill-rootkit" => GameMetaEn {
            badge: "STEALTH",
            short_hook: "Isometric stealth infiltration past sweeping spotlight cones",
            long_desc: &[
                "Infiltrate a glowing fiber-optic network grid while avoiding rotating 3D sentinel vision cones.",
                "Slip into shadow pockets, execute silent SIGKILL takedowns, and exfiltrate root keys.",
                "Triggering alarms floods the floor grid in pulsing crimson light."
            ],
            controls: &[("WASD / Arrows", "Move"), ("Space / E", "Kill / Hack"), ("X", "Decoy Ping"), ("R", "Restart")],
        },
        "depth-000" => GameMetaEn {
            badge: "ABYSS",
            short_hook: "Deep-sea 3D bathysphere roguelike with sonar & bioluminescence",
            long_desc: &[
                "Pilot a glowing 3D ASCII bathysphere into uncharted abyssal trenches.",
                "Pulse sonar [Space] to reveal hydrothermal O2 vents, salvage caches, and drifting bioluminescent jellyfish.",
                "Balance hull pressure, oxygen, and upgrades as depth plunges past 1,000 meters."
            ],
            controls: &[("WASD / Arrows", "Dive / Steer"), ("Space", "Sonar Pulse"), ("1-3 / Click", "Upgrade"), ("R", "Restart")],
        },
        "cargo-and-rust" => GameMetaEn {
            badge: "FREIGHTER",
            short_hook: "3D cutaway star-freighter survival & sector logistics",
            long_desc: &[
                "Command a battered 4-compartment star-freighter across hazardous jump sectors.",
                "Route power, extinguish hull fires, repair engines, and deliver high-value contracts before fuel expires.",
                "Watch glowing reactor coils and compartment pressure in live 3D ASCII cutaway."
            ],
            controls: &[("Arrows / Click", "Select Room"), ("Space / E", "Repair / Route"), ("Enter", "Jump Sector"), ("R", "Restart")],
        },
        "chrono-diff" => GameMetaEn {
            badge: "TIMELOOP",
            short_hook: "Cooperate with your own 3D time-loop ghost echoes",
            long_desc: &[
                "Tactical isometric puzzle-action where every loop spawns a glowing ghost silhouette replaying your prior run.",
                "Hold pressure plates, bait turrets, and synchronize switches with past versions of yourself.",
                "Avoid paradox collisions while unlocking all chamber seals."
            ],
            controls: &[("WASD / Arrows", "Move"), ("Space", "Interact / Rewind"), ("R", "Reset Stage")],
        },
        "bureau-of-ash" => GameMetaEn {
            badge: "NOIR",
            short_hook: "Noir 3D interrogation room, live ECG polygraph & dossiers",
            long_desc: &[
                "Interrogate suspects under a warm hanging desk lamp while tracking their live glowing polygraph pulse.",
                "Cross-check dossier timelines, press contradictions, and decide who walks and who burns.",
                "Click dossier tabs and interrogation actions directly with mouse or keys."
            ],
            controls: &[("Up/Down / Click", "Select Question"), ("Enter / Space", "Press / Verdict"), ("Tab", "Dossier"), ("R", "New Case")],
        },
        "autowar-cell" => GameMetaEn {
            badge: "AUTOBATTLER",
            short_hook: "3D bioluminescent petri-dish cell auto-battler",
            long_desc: &[
                "Draft and mutate glowing microbial cells inside a 3D illuminated petri dish.",
                "Position tanks, spitters, and healers on the grid, then watch volumetric cell armies clash in real time.",
                "Win 10 rounds of escalating evolutionary battles."
            ],
            controls: &[("Arrows / Click", "Place / Shop"), ("Enter / Space", "Buy / Start Round"), ("R", "New Run")],
        },
        "ashen-colony" => GameMetaEn {
            badge: "COLONY",
            short_hook: "3D frost-bunker survival under a shimmering ASCII aurora",
            long_desc: &[
                "Manage a 4-deck arctic bunker anchored around a glowing central thermal generator.",
                "Assign crew across decks, mine coal, stave off frost waves, and keep hope alive through the storm.",
                "Watch live aurora ribbons and falling snow across the 3D cutaway decks."
            ],
            controls: &[("Up/Down / Click", "Select Deck"), ("Left/Right", "Allocate Crew"), ("Space", "Overdrive"), ("R", "Restart")],
        },
        "blackjack" => GameMetaEn {
            badge: "21",
            short_hook: "3D felt casino table, chip stacks, splits & double-down",
            long_desc: &[
                "Classic 21 on a tilted 3D ASCII casino table bathed in warm overhead lamp glow.",
                "Hit, Stand, Double, or Split with crisp clickable cards and animated 3D chip towers.",
                "Track your streak and climb the high-roller bankroll."
            ],
            controls: &[("1 / H / Click", "Hit"), ("2 / S / Click", "Stand"), ("3 / D", "Double"), ("Up/Down", "Bet")],
        },
        "texas-holdem" => GameMetaEn {
            badge: "POKER",
            short_hook: "No-Limit Texas Hold'em on a 3D illuminated poker table",
            long_desc: &[
                "Face sharp AI rivals around a 3D ASCII felt table with glowing pot stacks and crisp Unicode cards.",
                "Check, call, raise, bluff, or shove all-in across pre-flop, flop, turn, and river.",
                "Full mouse buttons and instant keyboard shortcuts."
            ],
            controls: &[("1 / Click", "Check / Call"), ("2 / Click", "Raise"), ("3 / Click", "Fold"), ("4", "All-In")],
        },
        "baccarat" => GameMetaEn {
            badge: "VIP",
            short_hook: "High-stakes Punto Banco with 3D table lamp & roadmap",
            long_desc: &[
                "Bet Player, Banker, or Tie on a sleek 3D ASCII VIP table with authentic third-card rules.",
                "Track live streak beads and watch cards glide onto the lit felt.",
                "Fast rounds with instant re-bet."
            ],
            controls: &[("1-3 / Click", "Player / Banker / Tie"), ("Space / Enter", "Deal"), ("Up/Down", "Bet")],
        },
        "video-poker" => GameMetaEn {
            badge: "JACKS+",
            short_hook: "Jacks or Better with clickable holds & Royal Flush sparks",
            long_desc: &[
                "Hold any combination of 5 crisp cards by clicking them or pressing 1–5, then draw for payouts up to 800x.",
                "Illuminated 3D cabinet backdrop erupts in golden ASCII sparks on big hands.",
                "Clean paytable right in the HUD."
            ],
            controls: &[("1-5 / Click", "Hold Card"), ("Space / Enter", "Deal / Draw"), ("Up/Down", "Bet")],
        },
        "three-card-poker" => GameMetaEn {
            badge: "3-CARD",
            short_hook: "Fast Ante + Pair Plus poker on a 3D velvet table",
            long_desc: &[
                "Three-card showdown against the dealer's Queen-high qualifier plus Pair Plus bonus payouts.",
                "Watch 3D chips slide under warm lamp light as you decide Play or Fold.",
                "Snappy pace built for quick streaks."
            ],
            controls: &[("Space / Click", "Deal / Play"), ("F / X", "Fold"), ("Up/Down", "Adjust Bet")],
        },
        "seka-ochko" => GameMetaEn {
            badge: "CLASSIC",
            short_hook: "Seka & 21 Ochko showdown on a glowing 3D felt table",
            long_desc: &[
                "Beloved Eastern-European card classic with 36-card deck, two-ace Golden Point, and bold raises.",
                "Play crisp Unicode cards over a warm 3D ASCII table with 3D chip stacks.",
                "One-click actions or instant keyboard play."
            ],
            controls: &[("Space / Click", "Draw / Call"), ("Enter", "Stand / Show"), ("Up/Down", "Bet")],
        },
        "symbolic-debt" => GameMetaEn {
            badge: "DECKBUILDER",
            short_hook: "Occult 3D ritual table deckbuilder — pay the debt in blood & glyphs",
            long_desc: &[
                "Face escalating cosmic debt collectors across a moody 3D candlelit altar table.",
                "Draft synergetic glyph cards, manage curses, and trigger explosive combo chains.",
                "Glowing ritual sigils pulse on the table surface as combos fire."
            ],
            controls: &[("Arrows / Click", "Select Card"), ("Space / Enter", "Play Card"), ("E", "End Turn"), ("R", "New Run")],
        },
        "devils-ante" => GameMetaEn {
            badge: "ROGUELIKE",
            short_hook: "Balatro-style poker deckbuilder against the Devil's rising blind",
            long_desc: &[
                "Play enhanced poker hands on a dark crimson 3D ritual table to beat escalating blinds.",
                "Collect cursed relics and multiplier jokers between rounds to break the score ceiling.",
                "Click cards directly to select, play, or discard."
            ],
            controls: &[("1-8 / Click", "Toggle Card"), ("Space / Enter", "Play Hand"), ("X", "Discard"), ("R", "New Run")],
        },
        "roulette" => GameMetaEn {
            badge: "WHEEL",
            short_hook: "Spinning 3D ASCII roulette wheel, orbiting ball & clickable board",
            long_desc: &[
                "European single-zero roulette crowned by a live spinning 3D ASCII wheel and glowing ivory ball.",
                "Place straight, red/black, odd/even, or dozen bets with mouse clicks or arrow keys.",
                "Camera subtly zooms into the pocket as the ball settles."
            ],
            controls: &[("Arrows / Click", "Place Chips"), ("Space / Enter", "Spin Wheel"), ("Up/Down", "Chip Value")],
        },
        "craps" => GameMetaEn {
            badge: "DICE",
            short_hook: "3D tumbling ASCII dice with cast shadows & Pass/Come bets",
            long_desc: &[
                "Authentic casino craps table with two tumbling 3D shaded ASCII dice bouncing under warm table light.",
                "Bet Pass Line, Don't Pass, Field, or Hardways and ride hot shooter rolls.",
                "Full mouse buttons and keyboard play."
            ],
            controls: &[("1-4 / Click", "Select Bet"), ("Space / Enter", "Roll Dice"), ("Up/Down", "Chip Size")],
        },
        "sic-bo" => GameMetaEn {
            badge: "3-DICE",
            short_hook: "Three tumbling 3D ASCII dice — Small, Big & Triple jackpots",
            long_desc: &[
                "High-tempo ancient dice table with three illuminated 3D ASCII dice shaking inside a glowing cage.",
                "Wager on Small, Big, Specific Totals, or 150x Any-Triple hits.",
                "Instant clicks and rapid rolls."
            ],
            controls: &[("Arrows / Click", "Choose Bet"), ("Space / Enter", "Roll"), ("Up/Down", "Wager")],
        },
        "crazy-tty" => GameMetaEn {
            badge: "SHOW",
            short_hook: "Giant 3D glowing prize wheel with multipliers & bonus rounds",
            long_desc: &[
                "Game-show spectacle featuring a towering 3D ASCII prize wheel studded with glowing pegs and multipliers.",
                "Bet numbers or bonus wedges and watch top-slot multipliers ignite the stage in sparks.",
                "Dynamic zoom on big wheel drops."
            ],
            controls: &[("1-8 / Click", "Bet Wedge"), ("Space / Enter", "Spin"), ("Up/Down", "Stake")],
        },
        "liars-dice" => GameMetaEn {
            badge: "BLUFF",
            short_hook: "3D shaded dice cup bluffing showdown against cunning AI",
            long_desc: &[
                "Raise bids on total faces under the cups — or slam LIAR! to expose the bluff.",
                "3D shaded ASCII dice and cups sit under a moody tavern spotlight with cast shadows.",
                "Last player holding dice takes the pot."
            ],
            controls: &[("Arrows / Click", "Adjust Bid"), ("Enter", "Place Bid"), ("Space / X", "Call Liar!")],
        },
        "farkle-zonk" => GameMetaEn {
            badge: "PUSH-LUCK",
            short_hook: "Six 3D tumbling dice — lock combos or risk a Zonk bust",
            long_desc: &[
                "Roll 6 volumetric 3D ASCII dice, lock scoring straights and triples, and decide when to bank.",
                "Push too far and Zonk wipes the turn pot in crimson sparks.",
                "Click individual dice to toggle holds."
            ],
            controls: &[("1-6 / Click", "Hold Die"), ("Space", "Roll"), ("Enter", "Bank Score")],
        },
        "crash-ascent" => GameMetaEn {
            badge: "CRASH",
            short_hook: "3D ascending ASCII rocket, exhaust trail & nerve-wracking cashout",
            long_desc: &[
                "Watch a glowing 3D ASCII rocket blast upward leaving an incandescent spark trail while the camera zooms out.",
                "Cash out [Space / Click] before the multiplier explodes into 3D debris.",
                "Pure adrenaline with instant rounds."
            ],
            controls: &[("Space / Click", "Bet / Cash Out"), ("Up/Down", "Stake"), ("A", "Auto-Cashout")],
        },
        "mines-depth" => GameMetaEn {
            badge: "MINES",
            short_hook: "3D illuminated gem & mine grid — click tiles, cash out anytime",
            long_desc: &[
                "Uncover glowing emerald crystals on a 3D tilted obsidian grid while dodging hidden mines.",
                "Every safe tile raises your payout multiplier and brightens the board's glow.",
                "Click tiles directly with mouse or navigate with arrows."
            ],
            controls: &[("Arrows / Click", "Reveal Tile"), ("Enter / X", "Cash Out"), ("Up/Down", "Mine Count")],
        },
        "tty-buckshot" => GameMetaEn {
            badge: "NOIR",
            short_hook: "3D noir dealer table, volumetric shotgun & tactical shells",
            long_desc: &[
                "High-tension live/blank shell duel across a shadowed 3D ASCII dealer table under a single hanging lamp.",
                "Count shells, use tactical items (Magnifier, Saw, Handcuffs), and aim at yourself or the dealer.",
                "Muzzle flashes and shell sparks light the whole room."
            ],
            controls: &[("Left/Right / Click", "Aim Dealer / Self"), ("1-4", "Use Item"), ("Space / Enter", "Fire")],
        },
        "degen-tick" => GameMetaEn {
            badge: "100X",
            short_hook: "Leveraged 3D glowing candlestick chart — long, short or liquidate",
            long_desc: &[
                "Ride hyper-volatile synthetic candles rendered in glowing 3D ASCII ribbons with dynamic price lights.",
                "Open up to 100x Long or Short positions and close in profit before liquidation.",
                "Instant clickable Long / Short / Close controls."
            ],
            controls: &[("Up / L / Click", "Long"), ("Down / S / Click", "Short"), ("Space", "Close Position")],
        },
        "plinko" => GameMetaEn {
            badge: "PLINKO",
            short_hook: "3D tilted peg pyramid with glowing impact ripples & 1000x edges",
            long_desc: &[
                "Drop streams of glowing 3D ASCII orbs down a tilted pin pyramid.",
                "Every peg bounce emits light ripples and sparks on the way to corner jackpot buckets.",
                "Switch risk tiers and rapid-fire balls with click or Space."
            ],
            controls: &[("Space / Click", "Drop Ball"), ("Left/Right", "Risk Mode"), ("Up/Down", "Stake")],
        },
        "dice-limbo" => GameMetaEn {
            badge: "LIMBO",
            short_hook: "Dial your target multiplier from 1.05x to 1000x & roll",
            long_desc: &[
                "Classic crypto limbo & over/under dice on a sleek 3D glowing monolith display.",
                "Tune win probability vs multiplier in real time and launch lightning-fast rolls.",
                "Big hits detonate golden ASCII spark fountains."
            ],
            controls: &[("Left/Right", "Target Multiplier"), ("Space / Click", "Roll"), ("Up/Down", "Stake")],
        },
        "tower-keno" => GameMetaEn {
            badge: "TOWER",
            short_hook: "Climb a 3D illuminated tower floor by floor without tripping traps",
            long_desc: &[
                "Ascend a towering 3D ASCII spire picking safe stone tiles on each tier as the camera tracks upward.",
                "Each floor multiplies your stake; cash out at any height or push for the summit.",
                "Click tiles directly or use 1–4 / arrows."
            ],
            controls: &[("1-4 / Click", "Pick Tile"), ("Enter / X", "Cash Out"), ("Up/Down", "Difficulty")],
        },
        "turbo-roach" => GameMetaEn {
            badge: "DERBY",
            short_hook: "Isometric 3D spotlight cyber-roach derby & parimutuel odds",
            long_desc: &[
                "Back your favorite racer among 6 volumetric 3D ASCII cyber-roaches tearing down a spotlight track.",
                "Watch turbo surges, stumbles, and photo-finish sparks under dynamic stadium beams.",
                "Click a lane to pick your runner and start the race."
            ],
            controls: &[("1-6 / Click", "Pick Racer"), ("Space / Enter", "Start Race"), ("Up/Down", "Wager")],
        },
        "tty-arena" => GameMetaEn {
            badge: "ARENA",
            short_hook: "Isometric 3D gladiator colosseum — bet fighters & watch clashes",
            long_desc: &[
                "Wager on asymmetric ASCII gladiators battling in a torchlit 3D isometric colosseum.",
                "Every sword clash throws glowing sparks and shifts cast shadows across the arena sand.",
                "Compare fighter stats and odds before locking your bet."
            ],
            controls: &[("Left/Right / Click", "Pick Fighter"), ("Space / Enter", "Fight!"), ("Up/Down", "Wager")],
        },
        "scratch-tty" => GameMetaEn {
            badge: "SCRATCH",
            short_hook: "Metallic 3D ASCII scratch ticket with shimmering foil sparks",
            long_desc: &[
                "Scratch shimmering metallic ASCII foil cells with mouse clicks or Space to reveal matching prize symbols.",
                "Match 3 symbols for instant multipliers and golden spark celebrations.",
                "Quick tactile rounds with escalating ticket tiers."
            ],
            controls: &[("Arrows / Click", "Scratch Cell"), ("Space", "Reveal / Scratch All"), ("Enter", "New Ticket")],
        },
        _ => return None,
    })
}

pub fn game_badge(meta: &GameMeta, lang: Lang) -> &'static str {
    match lang {
        Lang::Ru => meta.badge,
        Lang::En => game_meta_en(meta.slug).map(|e| e.badge).unwrap_or(meta.badge),
    }
}

pub fn game_hook(meta: &GameMeta, lang: Lang) -> &'static str {
    match lang {
        Lang::Ru => meta.short_hook,
        Lang::En => game_meta_en(meta.slug)
            .map(|e| e.short_hook)
            .unwrap_or(meta.short_hook),
    }
}

pub fn game_long_desc(meta: &GameMeta, lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::Ru => meta.long_desc,
        Lang::En => game_meta_en(meta.slug)
            .map(|e| e.long_desc)
            .unwrap_or(meta.long_desc),
    }
}

pub fn game_controls(meta: &GameMeta, lang: Lang) -> &'static [(&'static str, &'static str)] {
    match lang {
        Lang::Ru => meta.controls,
        Lang::En => game_meta_en(meta.slug)
            .map(|e| e.controls)
            .unwrap_or(meta.controls),
    }
}
