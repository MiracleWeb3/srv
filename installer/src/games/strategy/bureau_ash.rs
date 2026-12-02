//! The Bureau of Ash — Noir detective interrogation!
//! MASSIVE scaled 48x36px animated suspect portrait (blinking eyes, sweat drops, nervous eyebrow
//! twitch, rising cigarette smoke), live scrolling pixel ECG heartbeat monitor (72->138 BPM on lies),
//! 3 clear Russian clue dossier cards & interrogation tactics [↑/↓] + [←/→/1-3] + [Space]!

use crate::audio::{Sfx, SfxKind};
use crate::engine::canvas::PixelCanvas;
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_bar_px, draw_gameover_card, draw_help_card, draw_here_marker,
    draw_start_card, draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::strategy::{wrap_text, Stage};
use crate::term::Key;

const PORT_W: usize = 48;
const PORT_H: usize = 36;
const ECG_LEN: usize = 128;

#[derive(Clone, Copy)]
struct ClueSpec {
    title: &'static str,
    detail: &'static str,
    probe_reply: &'static str,
    is_lie_key: bool,
}

#[derive(Clone, Copy)]
struct AlibiStage {
    statement: &'static str,
    clues: [ClueSpec; 3],
    break_reply: &'static str,
}

#[derive(Clone, Copy)]
struct CaseSpec {
    suspect: &'static str,
    case_title: &'static str,
    style: u8, // 0..4 distinct 48x36 portrait wardrobe/features
    stages: [AlibiStage; 2],
}

const CASES: &[CaseSpec] = &[
    CaseSpec {
        suspect: "Виктор Кроу",
        case_title: "Дело №1 · Кража в доке №4",
        style: 0,
        stages: [
            AlibiStage {
                statement: "«Я всю ночь играл в карты в баре «Якорь» и к порту даже не подходил!»",
                clues: [
                    ClueSpec {
                        title: "Чек из порта 02:14",
                        detail: "Пропуск на ворота дока №4, оплачен картой Кроу в 02:14.",
                        probe_reply: "«Э-э... это старый чек! Мало ли кто взял мою карту!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        title: "Колода карт",
                        detail: "Обычная колода из бара без единого отпечатка Кроу.",
                        probe_reply: "«Ну да, обычные карты. Я в ту ночь крупно выиграл.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Сухой зонт",
                        detail: "Чёрный зонт из прихожей, купленный неделю назад.",
                        probe_reply: "«Я редко ношу зонт. К делу это вообще не относится.»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Чёрт! Ладно, я был в доке, но внутрь склада не заходил!»",
            },
            AlibiStage {
                statement: "«У меня даже нет ключей от склада №4 — я стоял снаружи у ворот!»",
                clues: [
                    ClueSpec {
                        title: "Квитанция стоянки",
                        detail: "Счёт за парковку грузовика в прошлом месяце.",
                        probe_reply: "«Я честно плачу за стоянку. Проверьте бухгалтерию.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Пепел кубинской сигары",
                        detail: "Редкий пепел найден прямо у взломанного сейфа внутри склада.",
                        probe_reply: "«Кхм... мало ли кто в городе курит гаванские сигары!..»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        title: "Расписание парома",
                        detail: "Утренний рейс в 06:30 отошёл без единой задержки.",
                        probe_reply: "«Паромы ходят по часам, детектив. И что с того?»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Хватит! Я признаюсь — сейф вскрыл я! Забирайте протокол...»",
            },
        ],
    },
    CaseSpec {
        suspect: "Елена Варга",
        case_title: "Дело №2 · Яд в бокале на приёме",
        style: 1,
        stages: [
            AlibiStage {
                statement: "«Я не подходила к бокалу барона — весь вечер стояла у сцены с оркестром!»",
                clues: [
                    ClueSpec {
                        title: "Афиша концерта",
                        detail: "Программа бала: финальный вальс завершился в 22:00.",
                        probe_reply: "«Именно! Скрипач подтвердит, я слушала вальс.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Алая помада на фужере",
                        detail: "Редкий оттенок «Кармин №9» на краю отравленного бокала.",
                        probe_reply: "«Вздор!.. Это... это совпадение! Половина дам носит алый!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        title: "Перчатки дворецкого",
                        detail: "Чистые белые хлопковые перчатки без следов яда.",
                        probe_reply: "«Слуги здесь ни при чём, ищите настоящего убийцу.»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Хорошо, я взяла его бокал! Но я не могла его отравить!»",
            },
            AlibiStage {
                statement: "«Я просто пригубила вино! Откуда у меня вообще мог взяться цианид?!»",
                clues: [
                    ClueSpec {
                        title: "Флакон в ридикюле",
                        detail: "Спрятанный пузырёк с запахом горького миндаля в её сумочке.",
                        probe_reply: "«Не трогайте мою сумку!.. Это... это мои духи из Вены!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        title: "Приглашение на бал",
                        detail: "Именной золотой билет на имя графини Варги.",
                        probe_reply: "«Барон сам пригласил меня на этот приём.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Сломанная брошь",
                        detail: "Застёжка погнулась ещё на прошлой неделе.",
                        probe_reply: "«Я отдала её в починку только сегодня утром.»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Он разорил мою семью!.. Да, это был яд! Уведите меня...»",
            },
        ],
    },
    CaseSpec {
        suspect: "Артур Блейк",
        case_title: "Дело №3 · Поджог архива Бюро",
        style: 2,
        stages: [
            AlibiStage {
                statement: "«В 01:30, когда вспыхнул архив, я крепко спал дома за три квартала!»",
                clues: [
                    ClueSpec {
                        title: "Пропуск в подвал 01:22",
                        detail: "Журнал турникета записал вход Блейка за 8 минут до пожара.",
                        probe_reply: "«Сбой электроники!.. Я не заходил в подвал ночью!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        title: "Газета за вторник",
                        detail: "Свежий выпуск с прогнозом сильного дождя.",
                        probe_reply: "«Да, ливень шёл всю ночь. Самое время спать дома.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Карманные часы",
                        detail: "Старые часы остановились ещё в 18:00.",
                        probe_reply: "«Пора сменить пружину, они давно не ходят.»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Ну зашёл я в подвал за папкой! Но поджёг не я!»",
            },
            AlibiStage {
                statement: "«Огонь вспыхнул сам от гнилой проводки — я еле успел выбежать!»",
                clues: [
                    ClueSpec {
                        title: "Схема вентиляции",
                        detail: "Обычный инженерный чертёж подвала без правок.",
                        probe_reply: "«Вентиляция там старая, вот дым и пошёл быстро.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Обгоревшая опись",
                        detail: "Несколько страниц инвентаризации обуглены по краям.",
                        probe_reply: "«Жаль бумаги, конечно. Хорошо, что никто не погиб.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Зажигалка «А.Б.»",
                        detail: "Серебряная зажигалка найдена у канистры керосина в очаге огня.",
                        probe_reply: "«Я... я потерял её месяц назад! Кто-то подбросил!»",
                        is_lie_key: true,
                    },
                ],
                break_reply: "«Проклятье! Там лежало досье на меня... Я сжёг полку!»",
            },
        ],
    },
    CaseSpec {
        suspect: "Марко Сильва",
        case_title: "Дело №4 · Исчезнувший курьер",
        style: 3,
        stages: [
            AlibiStage {
                statement: "«Курьер отдал мне конверт в холле и сразу уехал на чёрном такси!»",
                clues: [
                    ClueSpec {
                        title: "Билет в театр",
                        detail: "Два неиспользованных билета на вечернюю оперу.",
                        probe_reply: "«Дела задержали, пришлось пропустить спектакль.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Камера внутреннего двора",
                        detail: "Такси уехало пустым, а курьера увели в личный лифт Сильвы.",
                        probe_reply: "«Плёнка мутная!.. Вы не докажете, что это был он!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        title: "Кофейная чашка",
                        detail: "Две чашки крепкого эспрессо в приёмной.",
                        probe_reply: "«Я пью кофе литрами, детектив. Это преступление?»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Ладно, мы поднялись в кабинет! Но он сам ушёл через двор!»",
            },
            AlibiStage {
                statement: "«Курьер забрал свой портфель и спокойно вышел через чёрный ход!»",
                clues: [
                    ClueSpec {
                        title: "Портфель за картиной",
                        detail: "Шифрованная сумка курьера с порванным ремнём в сейфе Сильвы.",
                        probe_reply: "«Вы... вы обыскали мой кабинет без ордера?!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        title: "Визитка адвоката",
                        detail: "Номер престижной конторы на центральном бульваре.",
                        probe_reply: "«Мой юрист скоро приедет, и этот фарс закончится.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Счёт за ужин",
                        detail: "Оплачен наличными в ресторане в 20:45.",
                        probe_reply: "«Отличное ризотто, рекомендую заглянуть туда.»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Всё, сдаюсь! Курьер заперт в подсобке — он жив!»",
            },
        ],
    },
    CaseSpec {
        suspect: "Инспектор Грей",
        case_title: "Дело №5 · Крот внутри Бюро Пепла",
        style: 4,
        stages: [
            AlibiStage {
                statement: "«Двадцать лет службы! Я никогда не передавал шифры за стены Бюро!»",
                clues: [
                    ClueSpec {
                        title: "Табель дежурств",
                        detail: "Стандартное расписание смен инспекторов за май.",
                        probe_reply: "«Я всегда проверяю смены лично. Порядок прежде всего.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Шифрограмма радиоузла",
                        detail: "В полночь с личного ключа Грея ушёл сигнал на частоту синдиката.",
                        probe_reply: "«Чушь!.. Систему взломали, я не подходил к рации!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        title: "Значок ветерана",
                        detail: "Наградной знак за безупречную выслугу лет.",
                        probe_reply: "«Заслужен кровью и бессонными ночами, коллега.»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Кто-то скопировал мой ключ! Зачем мне предавать Бюро?!»",
            },
            AlibiStage {
                statement: "«У меня нет ни единого мотива работать на синдикат — я чист!»",
                clues: [
                    ClueSpec {
                        title: "Квитанция химчистки",
                        detail: "Серый плащ сдан в чистку в понедельник утром.",
                        probe_reply: "«Дождь и пепел портят ткань, вот и сдал.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Фото академии 1998",
                        detail: "Выпускной снимок первого набора Бюро Пепла.",
                        probe_reply: "«Хорошие были времена... пока всё не прогнило.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        title: "Счёт «ПЕПЕЛ-09»",
                        detail: "Офшорный перевод 500 000$ от синдиката с личной подписью Грея.",
                        probe_reply: "«Откуда... откуда у тебя доступ к банковскому архиву?!»",
                        is_lie_key: true,
                    },
                ],
                break_reply: "«Блестяще, детектив... Бюро Пепла твоё. Надевай наручники.»",
            },
        ],
    },
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Start,
    Playing,
    Victory,
    GameOver,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tactic {
    Soft,  // Probe reaction & ECG safely (no patience loss)
    Press, // Accuse firmly (breaks alibi if right, costs 1 patience if wrong!)
}

struct BureauAshGame {
    w: usize,
    h: usize,
    th: Theme,
    rng: Rng,
    phase: Phase,
    help_open: bool,
    ever_played: bool,
    score: i64,
    best: i64,
    t: f32,

    case_idx: usize,
    stage_idx: usize,
    selected_clue: usize,
    tactic: Tactic,
    patience: i32,
    probed_this_stage: [bool; 3],
    used_soft_probe: bool,

    // Live physiological & portrait animation state
    bpm: f32,
    target_bpm: f32,
    stress_timer: f32,
    talk_timer: f32,
    recoil_timer: f32,
    blink_timer: f32,
    blink_closed: f32,

    // Scrolling ECG ring buffer
    ecg: Vec<f32>,
    ecg_head: usize,
    ecg_phase: f32,
    ecg_sample_acc: f32,

    reply_ru: String,
    status_ru: String,
    cause_ru: String,
    tip_ru: String,
    particles: ParticlePool,
    popups: PopupManager,
}

impl BureauAshGame {
    fn new(w: usize, h: usize) -> Self {
        let mut g = Self {
            w,
            h,
            th: THEMES[0], // Obsidian Gold default
            rng: Rng::from_time(),
            phase: Phase::Start,
            help_open: false,
            ever_played: false,
            score: 0,
            best: 0,
            t: 0.0,
            case_idx: 0,
            stage_idx: 0,
            selected_clue: 0,
            tactic: Tactic::Soft,
            patience: 3,
            probed_this_stage: [false; 3],
            used_soft_probe: false,
            bpm: 74.0,
            target_bpm: 74.0,
            stress_timer: 0.0,
            talk_timer: 0.8,
            recoil_timer: 0.0,
            blink_timer: 2.2,
            blink_closed: 0.0,
            ecg: vec![0.0; ECG_LEN],
            ecg_head: 0,
            ecg_phase: 0.0,
            ecg_sample_acc: 0.0,
            reply_ru: String::new(),
            status_ru: "Выбери улику [1-3 / ←→], тактику [↑/↓] и жми [Space] — следи за пульсом ЭКГ!".into(),
            cause_ru: String::new(),
            tip_ru: String::new(),
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        // Pre-fill ECG with calm baseline waveform so Start screen already has a crisp heartbeat!
        for _ in 0..ECG_LEN {
            g.advance_ecg_sample(1.0 / 32.0);
        }
        g.reply_ru = CASES[0].stages[0].statement.into();
        g
    }

    fn restart(&mut self) {
        self.phase = Phase::Playing;
        self.ever_played = true;
        self.score = 0;
        self.case_idx = 0;
        self.stage_idx = 0;
        self.selected_clue = 0;
        self.tactic = Tactic::Soft;
        self.patience = 3;
        self.probed_this_stage = [false; 3];
        self.used_soft_probe = false;
        self.bpm = 74.0;
        self.target_bpm = 74.0;
        self.stress_timer = 0.0;
        self.talk_timer = 1.2;
        self.recoil_timer = 0.0;
        self.particles.clear();
        self.popups.clear();
        self.reply_ru = CASES[0].stages[0].statement.into();
        self.status_ru = "Допрос начат! Проверь улики [МЯГКО] ради ЭКГ или сразу сломай ложь [ДАВИТЬ]!".into();
    }

    fn current_case(&self) -> &'static CaseSpec {
        &CASES[self.case_idx.min(CASES.len() - 1)]
    }

    fn current_stage(&self) -> &'static AlibiStage {
        &self.current_case().stages[self.stage_idx.min(1)]
    }

    fn advance_ecg_sample(&mut self, dt_step: f32) {
        let beats_per_sec = (self.bpm / 60.0).clamp(0.8, 3.0);
        self.ecg_phase = (self.ecg_phase + beats_per_sec * dt_step) % 1.0;
        let p = self.ecg_phase;
        // Authentic P-QRS-T cardiac complex!
        let v = if (0.10..0.18).contains(&p) {
            // P wave
            ((p - 0.10) / 0.08 * std::f32::consts::PI).sin() * 0.18
        } else if (0.22..0.25).contains(&p) {
            // Q dip
            -((p - 0.22) / 0.03) * 0.22
        } else if (0.25..0.30).contains(&p) {
            // Sharp tall R peak (taller when pulse spikes!)
            let amp = 0.82 + ((self.bpm - 72.0) / 90.0).clamp(0.0, 0.35);
            ((p - 0.25) / 0.05 * std::f32::consts::PI).sin() * amp
        } else if (0.30..0.34).contains(&p) {
            // S trough
            -((p - 0.30) / 0.04 * std::f32::consts::PI).sin() * 0.36
        } else if (0.44..0.58).contains(&p) {
            // T wave
            ((p - 0.44) / 0.14 * std::f32::consts::PI).sin() * 0.28
        } else {
            0.0
        };
        self.ecg[self.ecg_head] = v;
        self.ecg_head = (self.ecg_head + 1) % ECG_LEN;
    }

    fn execute_interrogation(&mut self, sfx: &mut Sfx) {
        let stage = self.current_stage();
        let clue = &stage.clues[self.selected_clue];
        self.talk_timer = 1.6;

        match self.tactic {
            Tactic::Soft => {
                self.probed_this_stage[self.selected_clue] = true;
                self.used_soft_probe = true;
                self.reply_ru = clue.probe_reply.into();
                if clue.is_lie_key {
                    // Dramatic lie spike 72 -> 136..140 BPM!
                    self.target_bpm = self.rng.range_f32(134.0, 141.0);
                    self.stress_timer = 5.5;
                    sfx.play(SfxKind::Laser);
                    self.popups.push(
                        (self.w as f32) * 0.72,
                        5.0,
                        "СКАЧОК ЭКГ: 138 УД/М!",
                        self.th.bg,
                        self.th.bad,
                    );
                    self.status_ru = format!(
                        "ПУЛЬС ВЗЛЕТЕЛ! «{}» задело ложь — переключи [↑/↓] на ДАВИТЬ и бей [Space]!",
                        clue.title
                    );
                } else {
                    self.target_bpm = self.rng.range_f32(71.0, 77.0);
                    self.stress_timer = 1.2;
                    sfx.play(SfxKind::Card);
                    self.popups.push(
                        (self.w as f32) * 0.72,
                        5.0,
                        "ПУЛЬС РОВНЫЙ (74)",
                        self.th.bg,
                        self.th.good,
                    );
                    self.status_ru = format!(
                        "Подозреваемый спокоен на улике «{}». Проверь другую улику [1-3 / ←→]!",
                        clue.title
                    );
                }
            }
            Tactic::Press => {
                if clue.is_lie_key {
                    // Alibi shattered!
                    let bonus = if self.used_soft_probe { 300 } else { 480 };
                    self.score += bonus;
                    self.best = self.best.max(self.score);
                    self.target_bpm = 142.0;
                    self.stress_timer = 3.2;
                    self.recoil_timer = 0.65;
                    sfx.play(SfxKind::Win);
                    self.particles.burst(
                        &mut self.rng,
                        (self.w as f32) * 0.24,
                        (self.h as f32) * 0.7,
                        18,
                        28.0,
                        self.th.gold,
                        self.th.bad,
                        8.0,
                    );
                    self.popups.push(
                        (self.w as f32) * 0.50,
                        6.0,
                        format!("ЛОЖЬ РАСКРЫТА! +{}", bonus),
                        self.th.bg,
                        self.th.gold,
                    );

                    if self.stage_idx == 0 {
                        self.stage_idx = 1;
                        self.selected_clue = 0;
                        self.probed_this_stage = [false; 3];
                        self.used_soft_probe = false;
                        self.tactic = Tactic::Soft;
                        let next_st = self.current_stage();
                        self.reply_ru = format!("{}  {}", stage.break_reply, next_st.statement);
                        self.status_ru = "Алиби треснуло (1/2)! Добей второе противоречие и выбей признание!".into();
                    } else if self.case_idx + 1 < CASES.len() {
                        self.case_idx += 1;
                        self.stage_idx = 0;
                        self.selected_clue = 0;
                        self.probed_this_stage = [false; 3];
                        self.used_soft_probe = false;
                        self.tactic = Tactic::Soft;
                        self.patience = (self.patience + 1).min(3);
                        self.target_bpm = 74.0;
                        self.stress_timer = 0.0;
                        let nc = self.current_case();
                        self.reply_ru = nc.stages[0].statement.into();
                        self.status_ru = format!(
                            "ДЕЛО РАСКРЫТО! Новый подозреваемый: {} ({})",
                            nc.suspect, nc.case_title
                        );
                    } else {
                        self.score += 600;
                        self.best = self.best.max(self.score);
                        self.phase = Phase::Victory;
                        self.cause_ru = "Все 5 дел Бюро Пепла раскрыты, крот обезврежен!".into();
                        self.tip_ru = "Высший класс сыска! Нажми [Space], чтобы пройти допросы без единой подсказки ЭКГ.".into();
                    }
                } else {
                    // Wrong accusation costs 1 patience!
                    self.patience -= 1;
                    self.target_bpm = 70.0;
                    self.stress_timer = 0.0;
                    sfx.play(SfxKind::Crash);
                    self.popups.push(
                        (self.w as f32) * 0.50,
                        6.0,
                        "МИМО! -1 ДОВЕРИЕ",
                        self.th.bg,
                        self.th.bad,
                    );
                    if self.patience <= 0 {
                        self.phase = Phase::GameOver;
                        self.cause_ru = format!(
                            "Адвокат сорвал допрос ({}) — слишком много ложных обвинений!",
                            self.current_case().suspect
                        );
                        self.tip_ru = "Совет: сначала прощупай улику в режиме [МЯГКО] — если пульс скакнёт выше 130, это ложь!".into();
                    } else {
                        self.reply_ru = format!(
                            "«Ха! Улика «{}» ничего не доказывает! Вы тратите моё время, детектив.»",
                            clue.title
                        );
                        self.status_ru = format!(
                            "Промах! Осталось попыток: {}/3. Проверь реакцию ЭКГ режимом [МЯГКО]!",
                            self.patience
                        );
                    }
                }
            }
        }
    }

    /// Renders a rich 48x36 noir chiaroscuro pixel portrait into an offscreen buffer,
    /// then blits it smoothly scaled into the target screen pixel rectangle!
    fn render_suspect_portrait(&self, canvas: &mut PixelCanvas, dst_x: i32, dst_y: i32, dst_w: i32, dst_h: i32) {
        let mut buf = [rgb(14, 14, 18); PORT_W * PORT_H];
        let set = |b: &mut [Rgb; PORT_W * PORT_H], x: i32, y: i32, c: Rgb| {
            if x >= 0 && y >= 0 && (x as usize) < PORT_W && (y as usize) < PORT_H {
                b[y as usize * PORT_W + x as usize] = c;
            }
        };
        let fill = |b: &mut [Rgb; PORT_W * PORT_H], x0: i32, y0: i32, w: i32, h: i32, c: Rgb| {
            for yy in y0..(y0 + h) {
                for xx in x0..(x0 + w) {
                    set(b, xx, yy, c);
                }
            }
        };

        let style = self.current_case().style;
        let stressed = self.bpm > 102.0;
        let panic = self.bpm > 124.0;
        let recoil_dx = if self.recoil_timer > 0.0 {
            ((self.recoil_timer * 28.0).sin() * 2.0).round() as i32
        } else {
            0
        };

        // 1. Noir interrogation wall with warm overhead lamp cone & venetian blind light slats
        for y in 0..PORT_H as i32 {
            for x in 0..PORT_W as i32 {
                let dx = (x - 16) as f32 / 30.0;
                let dy = (y - 4) as f32 / 36.0;
                let lamp = (1.0 - (dx * dx * 1.4 + dy * dy * 0.8).sqrt()).clamp(0.0, 1.0);
                let blind = if (y % 5) < 2 && x < 20 { 0.14 } else { 0.0 };
                let base = lerp_rgb(rgb(14, 15, 20), rgb(44, 38, 32), (lamp * 0.72 + blind).clamp(0.0, 1.0));
                set(&mut buf, x, y, base);
            }
        }

        let cx = 24 + recoil_dx;

        // 2. Trenchcoat shoulders & wardrobe per suspect
        let coat_dark = match style {
            0 => rgb(36, 32, 30),
            1 => rgb(52, 24, 34),
            2 => rgb(34, 38, 44),
            3 => rgb(28, 30, 42),
            _ => rgb(32, 34, 38),
        };
        let coat_lit = lerp_rgb(coat_dark, rgb(124, 108, 86), 0.38);
        for y in 26..36 {
            let half = 12 + (y - 26) * 2;
            for x in (cx - half)..=(cx + half) {
                let side_col = if x < cx - 2 { coat_lit } else { coat_dark };
                set(&mut buf, x, y, side_col);
            }
        }
        // Shirt V-neck & tie / bowtie / scarf
        for y in 26..36 {
            let v_w = (34 - y).max(1) / 3 + 1;
            fill(&mut buf, cx - v_w, y, v_w * 2 + 1, 1, rgb(214, 206, 192));
        }
        if style == 3 {
            // Bowtie
            fill(&mut buf, cx - 3, 28, 7, 2, rgb(186, 62, 74));
            set(&mut buf, cx, 28, rgb(236, 190, 96));
        } else if style == 1 {
            // Pearl necklace & fur collar
            fill(&mut buf, cx - 10, 26, 21, 2, rgb(164, 144, 126));
            for px in (-4..=4).step_by(2) {
                set(&mut buf, cx + px, 28, rgb(242, 236, 224));
            }
        } else {
            // Classic noir tie
            let tie = if style == 4 { rgb(176, 56, 68) } else { rgb(72, 60, 56) };
            fill(&mut buf, cx - 1, 28, 3, 8, tie);
        }

        // 3. Neck & sculpted 3-tone noir face
        let skin_lit = rgb(214, 182, 152);
        let skin_mid = rgb(176, 144, 118);
        let skin_sh = rgb(118, 92, 76);
        fill(&mut buf, cx - 3, 23, 7, 5, skin_sh);
        fill(&mut buf, cx - 3, 23, 3, 5, skin_mid);

        // Head oval (y = 8..24, width ~16..18)
        for y in 8..25 {
            let ny = (y as f32 - 16.0) / 8.8;
            let hw = ((1.0 - ny * ny).max(0.0).sqrt() * 8.6).round() as i32;
            for x in (cx - hw)..=(cx + hw) {
                // Chiaroscuro left-lit, right-shadowed face
                let c = if x < cx - 2 {
                    skin_lit
                } else if x < cx + 3 {
                    skin_mid
                } else {
                    skin_sh
                };
                set(&mut buf, x, y, c);
            }
        }
        // Subtle nose bridge & cheek shadow
        fill(&mut buf, cx, 14, 2, 5, skin_sh);
        set(&mut buf, cx - 1, 18, skin_lit);
        // Ears
        fill(&mut buf, cx - 9, 15, 2, 4, skin_mid);
        fill(&mut buf, cx + 8, 15, 2, 4, skin_sh);

        // Optional scar on Suspect 2 (Arthur Blake)
        if style == 2 {
            set(&mut buf, cx + 3, 17, rgb(168, 76, 78));
            set(&mut buf, cx + 4, 18, rgb(168, 76, 78));
            set(&mut buf, cx + 5, 19, rgb(168, 76, 78));
        }

        // 4. Hat / Hair silhouette
        match style {
            0 => {
                // Classic Noir Fedora!
                fill(&mut buf, cx - 14, 10, 29, 2, rgb(42, 38, 36));
                fill(&mut buf, cx - 14, 10, 14, 1, rgb(84, 76, 68));
                fill(&mut buf, cx - 9, 4, 19, 6, rgb(48, 44, 42));
                fill(&mut buf, cx - 9, 8, 19, 2, rgb(172, 134, 68)); // Hat band
                fill(&mut buf, cx - 9, 4, 8, 4, rgb(76, 68, 62));
            }
            1 => {
                // Noir Beret + wavy dark hair
                fill(&mut buf, cx - 10, 10, 3, 14, rgb(32, 24, 28));
                fill(&mut buf, cx + 8, 10, 3, 14, rgb(24, 18, 22));
                fill(&mut buf, cx - 11, 5, 20, 5, rgb(124, 44, 58));
                fill(&mut buf, cx - 10, 6, 9, 2, rgb(168, 68, 82));
            }
            2 => {
                // Swept silver-grey hair
                fill(&mut buf, cx - 9, 6, 19, 5, rgb(104, 108, 118));
                fill(&mut buf, cx - 8, 7, 10, 2, rgb(146, 152, 162));
            }
            3 => {
                // Slick dark hair + neat mustache
                fill(&mut buf, cx - 9, 6, 19, 5, rgb(24, 26, 36));
                fill(&mut buf, cx - 5, 7, 8, 1, rgb(66, 74, 96));
                fill(&mut buf, cx - 4, 20, 9, 1, rgb(30, 28, 34));
            }
            _ => {
                // Inspector Grey: high collar + iron grey hair
                fill(&mut buf, cx - 9, 6, 19, 5, rgb(84, 88, 98));
                fill(&mut buf, cx - 12, 23, 5, 6, rgb(52, 56, 64));
                fill(&mut buf, cx + 8, 23, 5, 6, rgb(34, 38, 44));
            }
        }

        // 5. Animated Eyebrows (nervous twitch when lying/stressed!)
        let brow_col = rgb(36, 30, 28);
        let twitch = if stressed && ((self.t * 9.0).sin() > 0.45) { -1 } else { 0 };
        fill(&mut buf, cx - 6, 13 + twitch, 5, 1, brow_col);
        fill(&mut buf, cx + 2, 13, 5, 1, brow_col);

        // 6. Animated Blinking & Darting Eyes!
        let blink = self.blink_closed > 0.0;
        let pupil_shift = if panic {
            ((self.t * 4.2).sin().round()) as i32
        } else if stressed {
            if (self.t * 1.8).sin() > 0.3 { 1 } else { 0 }
        } else {
            0
        };
        if blink {
            fill(&mut buf, cx - 6, 15, 4, 1, rgb(42, 34, 30));
            fill(&mut buf, cx + 2, 15, 4, 1, rgb(42, 34, 30));
        } else {
            // Sclera
            fill(&mut buf, cx - 6, 15, 4, 2, rgb(236, 234, 226));
            fill(&mut buf, cx + 2, 15, 4, 2, rgb(216, 212, 204));
            // Pupils
            let lp = (cx - 5 + pupil_shift).clamp(cx - 6, cx - 3);
            let rp = (cx + 3 + pupil_shift).clamp(cx + 2, cx + 5);
            fill(&mut buf, lp, 15, 2, 2, rgb(24, 28, 36));
            fill(&mut buf, rp, 15, 2, 2, rgb(24, 28, 36));
        }

        // Round noir spectacles on Suspects 1 & 4
        if style == 1 || style == 4 {
            let rim = rgb(198, 174, 114);
            for dx in -7..=-2 {
                set(&mut buf, cx + dx, 14, rim);
                set(&mut buf, cx + dx, 17, rim);
            }
            for dx in 2..=7 {
                set(&mut buf, cx + dx, 14, rim);
                set(&mut buf, cx + dx, 17, rim);
            }
            set(&mut buf, cx - 1, 15, rim);
            set(&mut buf, cx, 15, rim);
            set(&mut buf, cx + 1, 15, rim);
        }

        // 7. Animated Mouth (talking / tense grimace)
        let mouth_open = self.talk_timer > 0.0 && ((self.t * 11.0).sin() > 0.0);
        let mouth_col = if style == 1 { rgb(176, 52, 66) } else { rgb(98, 62, 58) };
        if mouth_open {
            fill(&mut buf, cx - 3, 21, 7, 2, rgb(44, 28, 28));
            fill(&mut buf, cx - 2, 21, 5, 1, mouth_col);
        } else if panic {
            fill(&mut buf, cx - 3, 21, 7, 1, mouth_col);
            set(&mut buf, cx - 4, 22, mouth_col);
            set(&mut buf, cx + 4, 22, mouth_col);
        } else {
            fill(&mut buf, cx - 3, 21, 7, 1, mouth_col);
        }

        // 8. Animated Sweat Drops on temple when nervous / lying!
        if stressed {
            let drop_y = 12 + ((self.t * 4.5) as i32 % 8);
            set(&mut buf, cx - 7, drop_y, rgb(146, 222, 246));
            set(&mut buf, cx - 7, drop_y + 1, rgb(216, 244, 255));
            if panic {
                let drop2_y = 11 + (((self.t * 5.2) + 4.0) as i32 % 9);
                set(&mut buf, cx + 6, drop2_y, rgb(146, 222, 246));
                set(&mut buf, cx + 6, drop2_y + 1, rgb(216, 244, 255));
            }
        }

        // 9. Cigarette ember & curling rising smoke wisps on left edge!
        let cig_x = 8;
        let cig_y = 32;
        fill(&mut buf, cig_x - 4, cig_y, 5, 1, rgb(228, 224, 214));
        let ember = if (self.t * 3.0).sin() > 0.0 { rgb(246, 124, 58) } else { rgb(198, 76, 48) };
        set(&mut buf, cig_x + 1, cig_y, ember);
        for s in 0..24 {
            let sy = cig_y - 1 - s;
            if sy < 1 {
                break;
            }
            let wave = ((self.t * 2.2 - s as f32 * 0.32).sin() * (1.2 + s as f32 * 0.14)).round() as i32;
            let sx = cig_x + 1 + wave;
            let fade = (1.0 - s as f32 / 26.0) * 0.65;
            if sx >= 0 && (sx as usize) < PORT_W {
                let idx = sy as usize * PORT_W + sx as usize;
                buf[idx] = lerp_rgb(buf[idx], rgb(188, 194, 204), fade);
                if s > 5 && sx + 1 < PORT_W as i32 {
                    let idx2 = sy as usize * PORT_W + (sx + 1) as usize;
                    buf[idx2] = lerp_rgb(buf[idx2], rgb(164, 170, 182), fade * 0.55);
                }
            }
        }

        // Blit 48x36 portrait cleanly scaled to `(dst_x, dst_y, dst_w, dst_h)`!
        let dw = dst_w.max(8);
        let dh = dst_h.max(8);
        for dy in 0..dh {
            let sy = ((dy * PORT_H as i32) / dh).clamp(0, PORT_H as i32 - 1) as usize;
            let row_off = sy * PORT_W;
            for dx in 0..dw {
                let sx = ((dx * PORT_W as i32) / dw).clamp(0, PORT_W as i32 - 1) as usize;
                canvas.set_px(dst_x + dx, dst_y + dy, buf[row_off + sx]);
            }
        }

        // Crisp dark-gold portrait frame
        let frame_c = if panic { self.th.bad } else { self.th.accent };
        canvas.stroke_rect_px(dst_x - 1, dst_y - 1, dw + 2, dh + 2, frame_c);
    }

    fn render_ecg_monitor(&self, canvas: &mut PixelCanvas, x0: i32, y0: i32, w: i32, h: i32) {
        if w < 12 || h < 8 {
            return;
        }
        let bg = rgb(10, 18, 17);
        let grid = rgb(20, 36, 32);
        canvas.fill_rect_px(x0, y0, w, h, bg);

        // Oscilloscope grid
        let step_x = (w / 10).max(6);
        let step_y = (h / 4).max(3);
        let mut gx = x0 + step_x;
        while gx < x0 + w - 1 {
            canvas.fill_rect_px(gx, y0 + 1, 1, h - 2, grid);
            gx += step_x;
        }
        let mut gy = y0 + step_y;
        while gy < y0 + h - 1 {
            canvas.fill_rect_px(x0 + 1, gy, w - 2, 1, grid);
            gy += step_y;
        }

        let trace_col = if self.bpm > 120.0 {
            self.th.bad
        } else if self.bpm > 96.0 {
            self.th.warn
        } else {
            self.th.good
        };

        // Plot scrolling ECG waveform smoothly across monitor width!
        let mid_y = y0 + (h * 60 / 100);
        let amp_y = (h as f32 * 0.42).max(3.0);
        let plot_w = (w - 4).max(4);
        let mut prev: Option<(i32, i32)> = None;
        for px in 0..plot_w {
            let sample_i = (px as usize * ECG_LEN) / plot_w as usize;
            let ring_i = (self.ecg_head + sample_i) % ECG_LEN;
            let val = self.ecg[ring_i];
            let sx = x0 + 2 + px;
            let sy = (mid_y as f32 - val * amp_y).round() as i32;
            let sy = sy.clamp(y0 + 2, y0 + h - 3);
            let age = px as f32 / plot_w as f32;
            let col = scale_rgb(trace_col, 0.35 + 0.65 * age);
            if let Some((lx, ly)) = prev {
                canvas.line_px(lx, ly, sx, sy, col);
            } else {
                canvas.set_px(sx, sy, col);
            }
            prev = Some((sx, sy));
        }
        if let Some((lx, ly)) = prev {
            canvas.fill_circle_px(lx, ly, 1, rgb(246, 250, 246));
        }

        canvas.stroke_rect_px(x0, y0, w, h, if self.bpm > 120.0 { self.th.bad } else { self.th.border });

        // Crisp BPM header badge inside top of ECG frame
        let hdr_row = (y0 / 2) as usize;
        let state_ru = if self.bpm > 122.0 {
            "СКАЧОК ЛЖИ!"
        } else if self.bpm > 96.0 {
            "НЕРВНИЧАЕТ"
        } else {
            "СПОКОЕН"
        };
        let label = format!(" ЭКГ: ♥ {:>3.0} УД/М · {} ", self.bpm, state_ru);
        canvas.put_pill((x0 + 2).max(0) as usize, hdr_row, &label, self.th.bg, trace_col, true);
    }
}

impl Game for BureauAshGame {
    fn title(&self) -> &str {
        "The Bureau of Ash"
    }

    fn resize(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
    }

    fn set_theme(&mut self, theme: Theme) {
        self.th = theme;
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if self.help_open {
            if matches!(key, Key::Help | Key::Space | Key::Enter | Key::Esc) {
                self.help_open = false;
                sfx.play(SfxKind::Select);
            }
            return;
        }
        if key == Key::Help {
            self.help_open = true;
            sfx.play(SfxKind::Select);
            return;
        }
        if key == Key::Restart {
            self.restart();
            sfx.play(SfxKind::Confirm);
            return;
        }

        match self.phase {
            Phase::Start => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.phase = Phase::Playing;
                    self.ever_played = true;
                    sfx.play(SfxKind::Confirm);
                }
            }
            Phase::GameOver | Phase::Victory => {
                if matches!(key, Key::Space | Key::Enter) {
                    self.restart();
                    sfx.play(SfxKind::Confirm);
                }
            }
            Phase::Playing => match key {
                Key::Left => {
                    self.selected_clue = (self.selected_clue + 2) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Right => {
                    self.selected_clue = (self.selected_clue + 1) % 3;
                    sfx.play(SfxKind::Select);
                }
                Key::Digit(d) if (1..=3).contains(&d) => {
                    self.selected_clue = (d - 1) as usize;
                    sfx.play(SfxKind::Select);
                }
                Key::Up | Key::Down => {
                    self.tactic = match self.tactic {
                        Tactic::Soft => Tactic::Press,
                        Tactic::Press => Tactic::Soft,
                    };
                    sfx.play(SfxKind::Select);
                }
                Key::Space | Key::Enter | Key::Action => {
                    self.execute_interrogation(sfx);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        self.particles.step(dt);
        self.popups.step(dt);

        self.talk_timer = (self.talk_timer - dt).max(0.0);
        self.recoil_timer = (self.recoil_timer - dt).max(0.0);

        // Natural blinking cadence (faster when stressed!)
        self.blink_closed = (self.blink_closed - dt).max(0.0);
        self.blink_timer -= dt;
        if self.blink_timer <= 0.0 {
            self.blink_closed = 0.14;
            self.blink_timer = if self.bpm > 105.0 {
                self.rng.range_f32(1.4, 2.5)
            } else {
                self.rng.range_f32(2.6, 4.4)
            };
        }

        // Calm pulse relaxation back toward baseline after stress window
        if self.stress_timer > 0.0 {
            self.stress_timer = (self.stress_timer - dt).max(0.0);
        } else {
            self.target_bpm = 74.0 + (self.t * 0.9).sin() * 2.5;
        }
        self.bpm += (self.target_bpm - self.bpm) * (dt * 3.8).min(1.0);

        // Advance scrolling ECG samples at steady 40 Hz sample rate
        self.ecg_sample_acc += dt;
        while self.ecg_sample_acc >= 0.025 {
            self.ecg_sample_acc -= 0.025;
            self.advance_ecg_sample(0.025);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let noir_top = lerp_rgb(self.th.bg, rgb(16, 14, 18), 0.72);
        let noir_bot = lerp_rgb(self.th.bg, rgb(10, 10, 14), 0.80);
        canvas.clear_grad_v(noir_top, noir_bot);

        let stage = Stage::compute(canvas.w, canvas.h);
        let margin_x = (canvas.w / 32).clamp(2, 6);
        let usable_w = canvas.w.saturating_sub(margin_x * 2);

        // Split vertical layout: Top (Massive Portrait + ECG + Testimony) & Bottom (3 Clue Cards)
        let card_rows = (stage.cell_h * 27 / 100).clamp(4, 10);
        let cards_row0 = stage.bot_row.saturating_sub(card_rows);
        let top_rows = cards_row0.saturating_sub(stage.top_row + 1).max(4);

        // Left: MASSIVE 48x36 scaled suspect portrait!
        let left_cols = (usable_w * 42 / 100).clamp(28, 114);
        let right_col0 = margin_x + left_cols + 2;
        let right_cols = usable_w.saturating_sub(left_cols + 2).max(24);

        let avail_port_w = left_cols as i32;
        let avail_port_h = (top_rows * 2).saturating_sub(2) as i32;
        // Preserve clean 4:3 portrait proportion while filling the left pane!
        let scale = (avail_port_w as f32 / PORT_W as f32)
            .min(avail_port_h as f32 / PORT_H as f32)
            .clamp(0.55, 2.45);
        let pw_draw = ((PORT_W as f32 * scale).round() as i32).min(avail_port_w);
        let ph_draw = ((PORT_H as f32 * scale).round() as i32).min(avail_port_h);
        let px_draw = margin_x as i32 + (avail_port_w - pw_draw) / 2;
        let py_draw = stage.px_y0 + 1 + (avail_port_h - ph_draw) / 2;

        self.render_suspect_portrait(canvas, px_draw, py_draw, pw_draw, ph_draw);

        // Suspect nameplate directly under portrait
        let case = self.current_case();
        let name_r = ((py_draw + ph_draw + 1) / 2).min(cards_row0 as i32 - 1).max(0) as usize;
        canvas.put_text_centered(
            margin_x,
            left_cols,
            name_r,
            &format!("{}  ·  {}", case.suspect, case.case_title),
            self.th.gold,
            None,
            true,
        );

        // Right-Top: Live Scrolling Pixel ECG Heartbeat Monitor!
        let ecg_rows = (top_rows * 44 / 100).clamp(4, 16);
        let ecg_x = right_col0 as i32;
        let ecg_y = stage.px_y0 + 1;
        let ecg_w = right_cols as i32;
        let ecg_h = (ecg_rows * 2).saturating_sub(1) as i32;
        self.render_ecg_monitor(canvas, ecg_x, ecg_y, ecg_w, ecg_h);

        // Right-Bottom: Suspect Testimony Box + Interrogation Tactic Switcher (`[↑/↓]`)
        let stmt_r0 = stage.top_row + ecg_rows;
        let stmt_h = top_rows.saturating_sub(ecg_rows).max(4);
        let panel_bg = lerp_rgb(self.th.bg2, self.th.panel, 0.75);
        canvas.draw_panel(
            right_col0,
            stmt_r0,
            right_cols,
            stmt_h,
            panel_bg,
            self.th.border,
            Some(("ПОКАЗАНИЯ ПОДОЗРЕВАЕМОГО", self.th.accent)),
            false,
        );

        let wrapped = wrap_text(&self.reply_ru, right_cols.saturating_sub(4));
        let max_text_lines = stmt_h.saturating_sub(4).max(1);
        for (i, line) in wrapped.iter().take(max_text_lines).enumerate() {
            canvas.put_text_clipped(
                right_col0 + 2,
                stmt_r0 + 1 + i,
                right_cols.saturating_sub(4),
                line,
                self.th.text,
                Some(panel_bg),
                i == 0,
            );
        }

        // Composure progress bar + Tactic Selector inside bottom of transcript box
        if stmt_h >= 5 {
            let tac_r = stmt_r0 + stmt_h - 2;
            let soft_on = self.tactic == Tactic::Soft;
            let press_on = self.tactic == Tactic::Press;
            let mut cx = right_col0 + 2;
            let w1 = canvas.put_pill(
                cx,
                tac_r,
                if soft_on { "▸ МЯГКО: тест ЭКГ" } else { "МЯГКО: тест ЭКГ" },
                if soft_on { self.th.bg } else { self.th.muted },
                if soft_on { self.th.accent2 } else { self.th.bg2 },
                soft_on,
            );
            cx += w1 + 2;
            if cx + 16 < right_col0 + right_cols {
                canvas.put_pill(
                    cx,
                    tac_r,
                    if press_on { "▸ ДАВИТЬ: обвинить!" } else { "ДАВИТЬ: обвинить!" },
                    if press_on { self.th.bg } else { self.th.muted },
                    if press_on { self.th.bad } else { self.th.bg2 },
                    press_on,
                );
            }
            // Tiny composure bar at top-right of panel
            let comp_frac = if self.stage_idx == 0 { 1.0 } else { 0.5 };
            let bw = (right_cols as i32 / 4).clamp(8, 22);
            draw_bar_px(
                canvas,
                (right_col0 + right_cols) as i32 - bw - 2,
                (stmt_r0 * 2) as i32,
                bw,
                1,
                comp_frac,
                self.th.warn,
                self.th.bad,
                rgb(24, 24, 30),
            );
        }

        // Bottom: 3 Clear Russian Clue Dossier Cards (`[1]`, `[2]`, `[3]`)
        let gap = 2usize;
        let cw = (usable_w.saturating_sub(gap * 2)) / 3;
        let stg = self.current_stage();
        for (i, clue) in stg.clues.iter().enumerate() {
            let cx = margin_x + i * (cw + gap);
            let sel = i == self.selected_clue;
            let probed = self.probed_this_stage[i];
            let card_bg = if sel {
                lerp_rgb(self.th.panel, self.th.accent, 0.14)
            } else {
                self.th.bg2
            };
            let bdr = if sel {
                if self.tactic == Tactic::Press { self.th.bad } else { self.th.gold }
            } else if probed {
                self.th.accent2
            } else {
                self.th.border
            };

            if sel {
                canvas.draw_focus_panel(cx, cards_row0, cw, card_rows, card_bg, bdr);
            } else {
                canvas.draw_panel(cx, cards_row0, cw, card_rows, card_bg, bdr, None, false);
            }

            let badge = format!("{}", i + 1);
            let used = canvas.put_pill(cx + 2, cards_row0 + 1, &badge, self.th.bg, bdr, true);
            canvas.put_text_clipped(
                cx + 2 + used + 1,
                cards_row0 + 1,
                cw.saturating_sub(used + 5),
                clue.title,
                if sel { self.th.gold } else { self.th.text },
                Some(card_bg),
                true,
            );

            let det_lines = wrap_text(clue.detail, cw.saturating_sub(4));
            for (li, dl) in det_lines.iter().take(card_rows.saturating_sub(3)).enumerate() {
                canvas.put_text_clipped(
                    cx + 2,
                    cards_row0 + 2 + li,
                    cw.saturating_sub(4),
                    dl,
                    self.th.muted,
                    Some(card_bg),
                    false,
                );
            }

            if probed && card_rows >= 5 {
                let tag = if clue.is_lie_key { "♥ СКАЧОК ЭКГ!" } else { "♥ Спокоен" };
                let tcol = if clue.is_lie_key { self.th.bad } else { self.th.good };
                canvas.put_text_clipped(
                    cx + 2,
                    cards_row0 + card_rows - 2,
                    cw.saturating_sub(4),
                    tag,
                    tcol,
                    Some(card_bg),
                    clue.is_lie_key,
                );
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Top stats + live banner + action buttons
        let stats = [
            ("ДЕЛО", format!("{}/{}", self.case_idx + 1, CASES.len()), self.th.accent2),
            ("АЛИБИ", format!("{}/2", self.stage_idx + 1), self.th.warn),
            ("ПУЛЬС", format!("{:.0} УД/М", self.bpm), if self.bpm > 120.0 { self.th.bad } else { self.th.good }),
            ("СЧЁТ", fmt_num(self.score), self.th.gold),
        ];
        draw_top_stats(canvas, &self.th, "The Bureau of Ash", &stats, Some((self.patience, 3)));
        draw_turn_banner(
            canvas,
            &self.th,
            1,
            &self.status_ru,
            if self.bpm > 120.0 { self.th.bad } else { self.th.accent },
        );

        let act_lbl = match self.tactic {
            Tactic::Soft => "Проверить ЭКГ",
            Tactic::Press => "ОБВИНИТЬ!",
        };
        let act_col = match self.tactic {
            Tactic::Soft => self.th.accent2,
            Tactic::Press => self.th.bad,
        };
        let btns = [
            ActionBtn::normal("←→ / 1-3", "Выбор улики", self.th.gold),
            ActionBtn::normal("↑ / ↓", "Мягко / Давить", self.th.warn),
            ActionBtn::primary("Space", act_lbl, act_col),
            ActionBtn::normal("R", "Заново", self.th.muted),
        ];
        draw_action_buttons(canvas, &self.th, &btns);

        if self.phase == Phase::Start {
            let pulse = 0.5 + 0.5 * (self.t * 4.0).sin();
            draw_here_marker(
                canvas,
                &self.th,
                (right_col0 + right_cols / 2).min(canvas.w.saturating_sub(4)),
                stage.top_row,
                "ЭКГ ПУЛЬС",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "BUREAU OF ASH",
                "Раскрой 5 дел: следи за живым пульсом ЭКГ и поймай ложь на уликах!",
                &[
                    ("♥", self.th.bad, "На лжи пульс скачет 72 → 138 УД/М и выступает пот"),
                    ("↑↓", self.th.accent2, "МЯГКО — безопасный тест ЭКГ; ДАВИТЬ — обвинение!"),
                    ("1-3", self.th.gold, "3 карточки улик — найди противоречие в алиби"),
                ],
                &[
                    ("←→ / 1-3", "Выбрать карточку улики из досье"),
                    ("↑ / ↓", "Переключить тактику: МЯГКО (тест) / ДАВИТЬ (удар)"),
                    ("Space / Enter", "Задать вопрос / Предъявить улику"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver || self.phase == Phase::Victory {
            let won = self.phase == Phase::Victory;
            draw_gameover_card(
                canvas,
                &self.th,
                if won { "ВСЕ ДЕЛА РАСКРЫТЫ!" } else { "ДОПРОС СОРВАН" },
                &self.cause_ru,
                &self.tip_ru,
                &format!(
                    "Дело: {}/{}  ·  Счёт: {}  ·  Рекорд: {}",
                    self.case_idx + 1,
                    CASES.len(),
                    fmt_num(self.score),
                    fmt_num(self.best)
                ),
                won,
                Some((px_draw + pw_draw / 2, py_draw + ph_draw / 2)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: THE BUREAU OF ASH",
                &[
                    "• Прочитай показания подозреваемого и 3 карточки улик внизу.",
                    "• Выбери улику [1-3 / ←→] и переключи тактику [↑ / ↓]:",
                    "  — [МЯГКО]: безопасная проверка. Если улика касается лжи, ЭКГ взлетит до 138!",
                    "  — [ДАВИТЬ]: прямое обвинение! Ломает алиби, но ошибка тратит 1 сердечко.",
                    "• За угадывание лжи сразу в режиме [ДАВИТЬ] без теста даётся +480 очков!",
                    "• У каждого из 5 подозреваемых 2 этапа алиби. Доведи дело до признания!",
                ],
            );
        }
    }

    fn score(&self) -> i64 {
        self.score
    }

    fn best(&self) -> i64 {
        self.best
    }

    fn ever_played(&self) -> bool {
        self.ever_played
    }
}

pub fn create_bureau_ash(w: usize, h: usize) -> Box<dyn Game> {
    Box::new(BureauAshGame::new(w, h))
}
