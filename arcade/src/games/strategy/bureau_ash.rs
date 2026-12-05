//! The Bureau of Ash — 32/64-bit HD Noir Detective Interrogation!
//! True chiaroscuro HD suspect portrait (`draw_hd_noir_portrait` with blinking eyes, sweat drops,
//! fedora, curling cigarette smoke), razor-sharp glowing `aa_line_hd` phosphor ECG polygraph
//! oscilloscope, structured case dossier & timeline, stress meter, alibi contradiction highlights,
//! stamped verdict feedback, and 6 rich multi-stage Russian noir cases!

use crate::audio::{Sfx, SfxKind};
use crate::engine::builders::{CardHud, Table3D};
use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{draw_hd_noir_portrait, HD_OUTLINE};
use crate::engine::lighting::{MaterialRamp, PointLight, ShadowCaster, Vec3};
use crate::engine::mesh3d::{mesh_box, mesh_humanoid};
use crate::engine::scene::{AsciiScene, HudAlign, HudBox, HudText, WorldCell};
use crate::engine::sprite::{ParticlePool, PopupManager};
use crate::engine::ui::{
    draw_action_buttons, draw_gameover_card, draw_help_card, draw_here_marker, draw_start_card,
    draw_top_stats, draw_turn_banner, fmt_num, ActionBtn,
};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Game, Rgb, Rng, Theme, THEMES};
use crate::games::strategy::{
    draw_bar_hd, draw_hud_bar, draw_modal_card, emit_3d_glyph, emit_3d_line, emit_3d_ring,
    handle_zoom_key, step_zoom, wrap_text, Stage,
};
use crate::i18n::{tr, Lang};
use crate::input::{HitAction, HitRegion};
use crate::term::Key;

const ECG_LEN: usize = 160;

#[derive(Clone, Copy)]
struct ClueSpec {
    tag: &'static str,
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
    code: &'static str,
    suspect: &'static str,
    role: &'static str,
    case_title: &'static str,
    location: &'static str,
    crime_time: &'static str,
    timeline: [&'static str; 3],
    style: usize,
    stages: [AlibiStage; 2],
}

const CASES: &[CaseSpec] = &[
    CaseSpec {
        code: "ДЕЛО №01-ДК",
        suspect: "Виктор Кроу",
        role: "Контрабандист, завсегдатай портовых доков",
        case_title: "Кража в доке №4",
        location: "Северный порт, склад №4",
        crime_time: "02:15 ночи",
        timeline: [
            "01:10 — замечен в баре «Якорь»",
            "02:14 — проход через ворота дока",
            "02:25 — взлом сейфа на складе №4",
        ],
        style: 0,
        stages: [
            AlibiStage {
                statement: "«Я всю ночь играл в карты в баре «Якорь» и к порту даже не подходил!»",
                clues: [
                    ClueSpec {
                        tag: "ДОКУМЕНТ",
                        title: "Чек из порта 02:14",
                        detail: "Пропуск на ворота дока №4, оплачен картой Кроу в 02:14.",
                        probe_reply: "«Э-э... это старый чек! Мало ли кто взял мою карту!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "ПРЕДМЕТ",
                        title: "Колода карт",
                        detail: "Обычная колода из бара без единого отпечатка Кроу.",
                        probe_reply: "«Ну да, обычные карты. Я в ту ночь крупно выиграл.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ВЕЩДОК",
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
                        tag: "КВИТАНЦИЯ",
                        title: "Квитанция стоянки",
                        detail: "Счёт за парковку грузовика в прошлом месяце.",
                        probe_reply: "«Я честно плачу за стоянку. Проверьте бухгалтерию.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "УЛИКА",
                        title: "Пепел кубинской сигары",
                        detail: "Редкий пепел найден прямо у взломанного сейфа внутри склада.",
                        probe_reply: "«Кхм... мало ли кто в городе курит гаванские сигары!..»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "АРХИВ",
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
        code: "ДЕЛО №02-ЯД",
        suspect: "Елена Варга",
        role: "Графиня, бывшая партнёрша дома барона",
        case_title: "Яд в бокале на приёме",
        location: "Зеркальный зал особняка",
        crime_time: "22:08 вечера",
        timeline: [
            "21:40 — барон поднимает тост на балу",
            "22:00 — финальный вальс в зале",
            "22:08 — барон теряет сознание у стола",
        ],
        style: 1,
        stages: [
            AlibiStage {
                statement: "«Я не подходила к бокалу барона — весь вечер стояла у сцены с оркестром!»",
                clues: [
                    ClueSpec {
                        tag: "БУМАГА",
                        title: "Афиша концерта",
                        detail: "Программа бала: финальный вальс завершился в 22:00.",
                        probe_reply: "«Именно! Скрипач подтвердит, я слушала вальс.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ХИМИЯ",
                        title: "Алая помада на фужере",
                        detail: "Редкий оттенок «Кармин №9» на краю отравленного бокала.",
                        probe_reply: "«Вздор!.. Это... это совпадение! Половина дам носит алый!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "ВЕЩДОК",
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
                        tag: "ОБЫСК",
                        title: "Флакон в ридикюле",
                        detail: "Спрятанный пузырёк с запахом горького миндаля в её сумочке.",
                        probe_reply: "«Не трогайте мою сумку!.. Это... это мои духи из Вены!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "ДОКУМЕНТ",
                        title: "Приглашение на бал",
                        detail: "Именной золотой билет на имя графини Варги.",
                        probe_reply: "«Барон сам пригласил меня на этот приём.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ПРЕДМЕТ",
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
        code: "ДЕЛО №03-ПЖ",
        suspect: "Артур Блейк",
        role: "Старший архивариус Бюро Пепла",
        case_title: "Поджог архива Бюро",
        location: "Подвал Бюро, сектор «С»",
        crime_time: "01:30 ночи",
        timeline: [
            "01:15 — охрана уходит на обход крыши",
            "01:22 — турникет фиксирует вход в подвал",
            "01:30 — срабатывает пожарная тревога",
        ],
        style: 2,
        stages: [
            AlibiStage {
                statement: "«В 01:30, когда вспыхнул архив, я крепко спал дома за три квартала!»",
                clues: [
                    ClueSpec {
                        tag: "ЖУРНАЛ",
                        title: "Пропуск в подвал 01:22",
                        detail: "Журнал турникета записал вход Блейка за 8 минут до пожара.",
                        probe_reply: "«Сбой электроники!.. Я не заходил в подвал ночью!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "ПРЕССА",
                        title: "Газета за вторник",
                        detail: "Свежий выпуск с прогнозом сильного дождя.",
                        probe_reply: "«Да, ливень шёл всю ночь. Самое время спать дома.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ПРЕДМЕТ",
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
                        tag: "ЧЕРТЁЖ",
                        title: "Схема вентиляции",
                        detail: "Обычный инженерный чертёж подвала без правок.",
                        probe_reply: "«Вентиляция там старая, вот дым и пошёл быстро.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "АРХИВ",
                        title: "Обгоревшая опись",
                        detail: "Несколько страниц инвентаризации обуглены по краям.",
                        probe_reply: "«Жаль бумаги, конечно. Хорошо, что никто не погиб.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ОЧАГ",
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
        code: "ДЕЛО №04-КР",
        suspect: "Марко Сильва",
        role: "Владелец импортной конторы «Сильва-Трейд»",
        case_title: "Исчезнувший курьер",
        location: "Офис Сильвы, 7-й этаж",
        crime_time: "21:10 вечера",
        timeline: [
            "20:55 — курьер входит в холл с портфелем",
            "21:04 — чёрное такси отъезжает пустым",
            "21:12 — личный лифт поднимается на 7-й этаж",
        ],
        style: 3,
        stages: [
            AlibiStage {
                statement: "«Курьер отдал мне конверт в холле и сразу уехал на чёрном такси!»",
                clues: [
                    ClueSpec {
                        tag: "БИЛЕТ",
                        title: "Билет в театр",
                        detail: "Два неиспользованных билета на вечернюю оперу.",
                        probe_reply: "«Дела задержали, пришлось пропустить спектакль.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ПЛЁНКА",
                        title: "Камера внутреннего двора",
                        detail: "Такси уехало пустым, а курьера увели в личный лифт Сильвы.",
                        probe_reply: "«Плёнка мутная!.. Вы не докажете, что это был он!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "БЫТ",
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
                        tag: "СЕЙФ",
                        title: "Портфель за картиной",
                        detail: "Шифрованная сумка курьера с порванным ремнём в сейфе Сильвы.",
                        probe_reply: "«Вы... вы обыскали мой кабинет без ордера?!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "КОНТАКТ",
                        title: "Визитка адвоката",
                        detail: "Номер престижной конторы на центральном бульваре.",
                        probe_reply: "«Мой юрист скоро приедет, и этот фарс закончится.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ЧЕК",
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
        code: "ДЕЛО №05-КР",
        suspect: "Инспектор Грей",
        role: "Ветеран-инспектор, начальник смены Бюро",
        case_title: "Крот внутри Бюро Пепла",
        location: "Радиоузел штаба Бюро",
        crime_time: "00:02 ночи",
        timeline: [
            "23:50 — Грей проверяет караул на этаже",
            "00:02 — радиоперехват на волне синдиката",
            "00:15 — срыв операции в южном квартале",
        ],
        style: 4,
        stages: [
            AlibiStage {
                statement: "«Двадцать лет службы! Я никогда не передавал шифры за стены Бюро!»",
                clues: [
                    ClueSpec {
                        tag: "СМЕНА",
                        title: "Табель дежурств",
                        detail: "Стандартное расписание смен инспекторов за май.",
                        probe_reply: "«Я всегда проверяю смены лично. Порядок прежде всего.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ПЕРЕХВАТ",
                        title: "Шифрограмма радиоузла",
                        detail: "В полночь с личного ключа Грея ушёл сигнал на частоту синдиката.",
                        probe_reply: "«Чушь!.. Систему взломали, я не подходил к рации!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "НАГРАДА",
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
                        tag: "КВИТАНЦИЯ",
                        title: "Квитанция химчистки",
                        detail: "Серый плащ сдан в чистку в понедельник утром.",
                        probe_reply: "«Дождь и пепел портят ткань, вот и сдал.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ФОТО",
                        title: "Фото академии 1998",
                        detail: "Выпускной снимок первого набора Бюро Пепла.",
                        probe_reply: "«Хорошие были времена... пока всё не прогнило.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "БАНК",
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
    CaseSpec {
        code: "ДЕЛО №06-ЭК",
        suspect: "Доктор Ланц",
        role: "Частный коллекционер антиквариата",
        case_title: "Последний экспресс на север",
        location: "Спальный вагон №2, купе люкс",
        crime_time: "03:40 ночи",
        timeline: [
            "03:15 — поезд проходит туннель у перевала",
            "03:40 — пропадает сапфир из купе министра",
            "03:55 — стоп-кран сорван в тамбуре №2",
        ],
        style: 0,
        stages: [
            AlibiStage {
                statement: "«Я не выходил из своего купе до самого рассвета — проводник подтвердит!»",
                clues: [
                    ClueSpec {
                        tag: "СЛЕД",
                        title: "Сажа на манжете плаща",
                        detail: "Свежая угольная пыль с крыши вагона на рукаве Ланца.",
                        probe_reply: "«Э-э... окно в коридоре было приоткрыто, вот и намело!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "БИЛЕТ",
                        title: "Компостер 1-го класса",
                        detail: "Билет до северной станции, пробит при посадке.",
                        probe_reply: "«Я всегда путешествую только первым классом.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ВЕЩДОК",
                        title: "Том стихов",
                        detail: "Закладка лежит на сотой странице, следов спешки нет.",
                        probe_reply: "«Поэзия прекрасно усыпляет под стук колёс.»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Хорошо, я выходил в тамбур подышать! Но купе министра было заперто!»",
            },
            AlibiStage {
                statement: "«Замок в люксе швейцарский — открыть его без мастер-ключа невозможно!»",
                clues: [
                    ClueSpec {
                        tag: "МЕНЮ",
                        title: "Счёт вагона-ресторана",
                        detail: "Чай и лимонный пирог заказаны ещё в 23:00.",
                        probe_reply: "«Отвратительный чай, кстати, больше туда не пойду.»",
                        is_lie_key: false,
                    },
                    ClueSpec {
                        tag: "ИНСТРУМЕНТ",
                        title: "Отмычка в трости",
                        detail: "Полая ручка трости Ланца хранит стальной слепок мастер-ключа.",
                        probe_reply: "«Стойте!.. Это... это антикварная часовая отвёртка!»",
                        is_lie_key: true,
                    },
                    ClueSpec {
                        tag: "СВИДЕТЕЛЬ",
                        title: "Показания кондуктора",
                        detail: "Кондуктор дремал в служебном купе до остановки поезда.",
                        probe_reply: "«Вот видите — никто меня в коридоре не видел.»",
                        is_lie_key: false,
                    },
                ],
                break_reply: "«Снимаю шляпу, детектив... Сапфир в подкладке саквояжа.»",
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
    Soft,
    Press,
}

struct BureauAshGame {
    w: usize,
    h: usize,
    th: Theme,
    lang: Lang,
    zoom: f32,
    target_zoom: f32,
    dossier_open: bool,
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

    // Live physiological & stamped verdict animation state
    bpm: f32,
    target_bpm: f32,
    stress_timer: f32,
    recoil_timer: f32,
    verdict_text: String,
    verdict_col: Rgb,
    verdict_timer: f32,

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
            lang: Lang::Ru,
            zoom: 1.0,
            target_zoom: 1.0,
            dossier_open: false,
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
            recoil_timer: 0.0,
            verdict_text: String::new(),
            verdict_col: THEMES[0].gold,
            verdict_timer: 0.0,
            ecg: vec![0.0; ECG_LEN],
            ecg_head: 0,
            ecg_phase: 0.0,
            ecg_sample_acc: 0.0,
            reply_ru: String::new(),
            status_ru: "Выбери улику [1-3 / ←→], тактику [↑/↓] и жми [Space] — следи за осциллографом ЭКГ!".into(),
            cause_ru: String::new(),
            tip_ru: String::new(),
            particles: ParticlePool::new(),
            popups: PopupManager::new(),
        };
        for _ in 0..ECG_LEN {
            g.advance_ecg_sample(1.0 / 40.0);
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
        self.recoil_timer = 0.0;
        self.verdict_text.clear();
        self.verdict_timer = 0.0;
        self.particles.clear();
        self.popups.clear();
        self.reply_ru = CASES[0].stages[0].statement.into();
        self.status_ru = "Допрос начат! Проверь улики [МЯГКО] по ЭКГ или сразу сломай ложь [ДАВИТЬ]!".into();
    }

    fn current_case(&self) -> &'static CaseSpec {
        &CASES[self.case_idx.min(CASES.len() - 1)]
    }

    fn current_stage(&self) -> &'static AlibiStage {
        &self.current_case().stages[self.stage_idx.min(1)]
    }

    fn stress_frac(&self) -> f32 {
        ((self.bpm - 70.0) / 72.0).clamp(0.0, 1.0)
    }

    fn case_en_meta(case_idx: usize) -> (&'static str, &'static str, &'static str, [&'static str; 3]) {
        match case_idx {
            0 => (
                "CASE #01-DK",
                "Victor Crow",
                "Dock #4 Vault Theft (02:15 AM)",
                [
                    "01:10 — Spotted at Anchor Bar",
                    "02:14 — Dock #4 gate badge swipe",
                    "02:25 — Warehouse #4 safe cracked",
                ],
            ),
            1 => (
                "CASE #02-PS",
                "Elena Varga",
                "Poisoned Goblet at Gala (22:08)",
                [
                    "21:40 — Baron raises banquet toast",
                    "22:00 — Final waltz ends in hall",
                    "22:08 — Baron collapses at table",
                ],
            ),
            2 => (
                "CASE #03-AR",
                "Arthur Blake",
                "Bureau Archive Arson (01:30 AM)",
                [
                    "01:15 — Guard leaves for roof patrol",
                    "01:22 — Basement turnstile entry",
                    "01:30 — Fire alarm erupts in wing C",
                ],
            ),
            3 => (
                "CASE #04-CR",
                "Marco Silva",
                "Vanished Courier (21:10)",
                [
                    "20:55 — Courier enters lobby with case",
                    "21:04 — Black cab departs empty",
                    "21:12 — Private elevator to 7th floor",
                ],
            ),
            4 => (
                "CASE #05-ML",
                "Inspector Grey",
                "Mole Inside Bureau (00:02 AM)",
                [
                    "23:50 — Grey inspects floor watch",
                    "00:02 — Syndicate cipher broadcast",
                    "00:15 — South district raid blown",
                ],
            ),
            _ => (
                "CASE #06-EX",
                "Dr. Lantz",
                "Northern Express Heist (03:40 AM)",
                [
                    "03:15 — Train enters mountain tunnel",
                    "03:40 — Sapphire stolen from suite",
                    "03:55 — Emergency brake pulled",
                ],
            ),
        }
    }

    fn stage_en_statement(case_idx: usize, stage_idx: usize) -> &'static str {
        match (case_idx, stage_idx) {
            (0, 0) => "\"I played cards at Anchor Bar all night and never went near Dock #4!\"",
            (0, _) => "\"I don't even have warehouse keys — I waited outside the gate!\"",
            (1, 0) => "\"I never touched the Baron's glass — I stood by the orchestra all evening!\"",
            (1, _) => "\"I merely sipped the wine! Where would I even get cyanide?!\"",
            (2, 0) => "\"At 01:30 when the archive burned, I was fast asleep three blocks away!\"",
            (2, _) => "\"Rotten wiring sparked the blaze — I barely escaped alive!\"",
            (3, 0) => "\"The courier handed me an envelope in the lobby and left in a black cab!\"",
            (3, _) => "\"He kept his briefcase and walked straight out the back alley!\"",
            (4, 0) => "\"Twenty years of service! I never leaked ciphers outside the Bureau!\"",
            (4, _) => "\"I have zero motive to serve the syndicate — my record is spotless!\"",
            (5, 0) => "\"I never left my sleeper cabin until dawn — ask the conductor!\"",
            _ => "\"That Swiss suite lock cannot be opened without a master key!\"",
        }
    }

    fn clue_en_copy(case_idx: usize, stage_idx: usize, clue_idx: usize) -> (&'static str, &'static str, &'static str) {
        match (case_idx, stage_idx, clue_idx) {
            (0, 0, 0) => ("RECEIPT", "Dock Gate Slip 02:14", "Gate pass paid with Crow's card at 02:14."),
            (0, 0, 1) => ("ITEM", "Deck of Cards", "Bar playing cards with no prints from Crow."),
            (0, 0, _) => ("PROP", "Dry Umbrella", "Black umbrella bought last week."),
            (0, _, 0) => ("SLIP", "Parking Receipt", "Truck parking bill from last month."),
            (0, _, 1) => ("ASH", "Cuban Cigar Ash", "Rare Havana ash found beside the cracked safe."),
            (0, _, _) => ("LOG", "Ferry Timetable", "06:30 ferry departed right on schedule."),

            (1, 0, 0) => ("PAPER", "Concert Program", "Gala bill: final waltz ended at 22:00."),
            (1, 0, 1) => ("CHEM", "Crimson Lipstick", "Rare Carmine #9 smear on the poisoned goblet."),
            (1, 0, _) => ("PROP", "Butler Gloves", "Clean white cotton gloves, zero traces."),
            (1, _, 0) => ("VIAL", "Hidden Purse Vial", "Bitter almond scent inside her evening bag."),
            (1, _, 1) => ("CARD", "Gala Invite", "Gold invitation addressed to Countess Varga."),
            (1, _, _) => ("ITEM", "Bent Brooch", "Clasp bent last week, sent for repair."),

            (2, 0, 0) => ("LOG", "Turnstile 01:22", "Electronic log shows Blake entered basement at 01:22."),
            (2, 0, 1) => ("NEWS", "Tuesday Paper", "Forecast warning of heavy midnight rain."),
            (2, 0, _) => ("ITEM", "Pocket Watch", "Old watch stopped at 18:00."),
            (2, _, 0) => ("PLAN", "Vent Blueprint", "Standard basement ventilation schematic."),
            (2, _, 1) => ("FILE", "Charred Ledger", "Inventory pages singed along the edge."),
            (2, _, _) => ("FIRE", "Lighter 'A.B.'", "Silver monogram lighter found by kerosene can."),

            (3, 0, 0) => ("STUB", "Opera Tickets", "Two unused seats for tonight's show."),
            (3, 0, 1) => ("REEL", "Courtyard CCTV", "Cab left empty; courier forced into Silva's lift."),
            (3, 0, _) => ("PROP", "Espresso Cups", "Two coffee cups in reception."),
            (3, _, 0) => ("SAFE", "Hidden Briefcase", "Torn encrypted courier bag locked in Silva's safe."),
            (3, _, 1) => ("CARD", "Lawyer Card", "Downtown defense firm contact."),
            (3, _, _) => ("BILL", "Dinner Receipt", "Paid cash at bistro at 20:45."),

            (4, 0, 0) => ("ROTA", "Shift Schedule", "Routine May inspector duty roster."),
            (4, 0, 1) => ("WIRE", "Radio Intercept", "Midnight cipher sent with Grey's personal key."),
            (4, 0, _) => ("PIN", "Service Medal", "Veteran badge for 20 years of duty."),
            (4, _, 0) => ("SLIP", "Dry Cleaner", "Grey coat dropped off Monday morning."),
            (4, _, 1) => ("FOTO", "Academy 1998", "First graduating class of Bureau of Ash."),
            (4, _, _) => ("BANK", "Account ASH-09", "$500k syndicate wire bearing Grey's signature."),

            (5, 0, 0) => ("SOOT", "Coal Soot Cuff", "Fresh roof-car coal dust on Lantz's coat sleeve."),
            (5, 0, 1) => ("STUB", "1st Class Ticket", "Punched at departure for northern terminus."),
            (5, 0, _) => ("BOOK", "Poetry Volume", "Bookmark resting undisturbed at page 100."),
            (5, _, 0) => ("MENU", "Dining Car Bill", "Tea and lemon tart ordered at 23:00."),
            (5, _, 1) => ("TOOL", "Hollow Cane Pick", "Steel master-key impression inside Lantz's cane."),
            _ => ("NOTE", "Conductor Log", "Attendant napped in cabin until braking."),
        }
    }

    fn set_verdict(&mut self, text: impl Into<String>, col: Rgb, dur: f32) {
        self.verdict_text = text.into();
        self.verdict_col = col;
        self.verdict_timer = dur;
    }

    fn advance_ecg_sample(&mut self, dt_step: f32) {
        let beats_per_sec = (self.bpm / 60.0).clamp(0.8, 3.0);
        self.ecg_phase = (self.ecg_phase + beats_per_sec * dt_step) % 1.0;
        let p = self.ecg_phase;
        let v = if (0.10..0.18).contains(&p) {
            ((p - 0.10) / 0.08 * std::f32::consts::PI).sin() * 0.18
        } else if (0.22..0.25).contains(&p) {
            -((p - 0.22) / 0.03) * 0.24
        } else if (0.25..0.30).contains(&p) {
            let amp = 0.84 + ((self.bpm - 72.0) / 85.0).clamp(0.0, 0.38);
            ((p - 0.25) / 0.05 * std::f32::consts::PI).sin() * amp
        } else if (0.30..0.34).contains(&p) {
            -((p - 0.30) / 0.04 * std::f32::consts::PI).sin() * 0.38
        } else if (0.44..0.58).contains(&p) {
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

        match self.tactic {
            Tactic::Soft => {
                self.probed_this_stage[self.selected_clue] = true;
                self.used_soft_probe = true;
                self.reply_ru = clue.probe_reply.into();
                if clue.is_lie_key {
                    self.target_bpm = self.rng.range_f32(134.0, 142.0);
                    self.stress_timer = 5.5;
                    self.set_verdict("СКАЧОК ЭКГ · ПРОТИВОРЕЧИЕ!", self.th.bad, 4.0);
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
                    self.set_verdict("ПУЛЬС РОВНЫЙ · АЛИБИ ЧИСТО", self.th.good, 2.5);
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
                        20,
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
                        self.set_verdict("АЛИБИ 1 СЛОМАНО!", self.th.gold, 3.2);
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
                        self.set_verdict("ДЕЛО ЗАКРЫТО · ПРИЗНАНИЕ!", self.th.good, 3.5);
                        let nc = self.current_case();
                        self.reply_ru = nc.stages[0].statement.into();
                        self.status_ru = format!(
                            "ДЕЛО РАСКРЫТО! Новый подозреваемый: {} ({})",
                            nc.suspect, nc.case_title
                        );
                    } else {
                        self.score += 700;
                        self.best = self.best.max(self.score);
                        self.set_verdict("ВСЕ ДЕЛА РАСКРЫТЫ!", self.th.gold, 5.0);
                        self.phase = Phase::Victory;
                        self.cause_ru = "Все 6 дел Бюро Пепла раскрыты, преступники обезврежены!".into();
                        self.tip_ru = "Высший класс сыска! Нажми [Space], чтобы пройти допросы без подсказок ЭКГ.".into();
                    }
                } else {
                    self.patience -= 1;
                    self.target_bpm = 70.0;
                    self.stress_timer = 0.0;
                    self.set_verdict("ЛОЖНОЕ ОБВИНЕНИЕ · -1 ДОВЕРИЕ", self.th.bad, 3.2);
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

    /// Razor-sharp glowing `aa_line_hd` phosphor CRT oscilloscope + calibrated grid + live stress gauge!
    fn render_ecg_oscilloscope(&self, canvas: &mut PixelCanvas, x0: i32, y0: i32, w: i32, h: i32) {
        if w < 24 || h < 10 {
            return;
        }
        // Deep phosphor CRT screen backdrop
        canvas.fill_rect_grad_v_hd(x0, y0, w, h, rgb(7, 16, 15), rgb(11, 24, 21));

        // Subtle CRT graticule grid (vertical + horizontal divisions + center axis)
        let grid_col = rgb(18, 42, 36);
        let grid_sub = rgb(14, 32, 28);
        let step_x = (w / 12).max(10);
        let step_y = (h / 4).max(3);
        let mut gx = x0 + step_x;
        while gx < x0 + w - 2 {
            canvas.fill_rect_hd(gx, y0 + 2, 1, h - 4, grid_col);
            gx += step_x;
        }
        let mut gy = y0 + step_y;
        while gy < y0 + h - 2 {
            canvas.fill_rect_hd(x0 + 2, gy, w - 4, 1, grid_sub);
            gy += step_y;
        }

        // Stress threshold dashed danger reference line near top
        let thresh_y = y0 + (h * 26 / 100);
        let mut tx = x0 + 4;
        while tx < x0 + w - 6 {
            canvas.fill_rect_hd(tx, thresh_y, 3, 1, rgb(92, 36, 42));
            tx += 7;
        }

        let trace_col = if self.bpm > 120.0 {
            rgb(252, 86, 102)
        } else if self.bpm > 96.0 {
            rgb(248, 192, 78)
        } else {
            rgb(96, 246, 164)
        };
        let core_hi = lerp_rgb(trace_col, rgb(252, 255, 248), 0.55);

        // Plot smooth anti-aliased phosphor ECG trace across full HD width!
        let mid_y = y0 + (h * 62 / 100);
        let amp_y = (h as f32 * 0.44).max(4.0);
        let plot_w = (w - 8).max(8);
        let samples = (plot_w / 2).clamp(28, ECG_LEN as i32);
        let mut prev: Option<(f32, f32)> = None;
        for i in 0..samples {
            let frac = i as f32 / (samples - 1).max(1) as f32;
            let sample_i = ((frac * (ECG_LEN - 1) as f32).round() as usize).min(ECG_LEN - 1);
            let ring_i = (self.ecg_head + sample_i) % ECG_LEN;
            let val = self.ecg[ring_i];
            let fx = (x0 + 4) as f32 + frac * (plot_w - 1) as f32;
            let fy = (mid_y as f32 - val * amp_y).clamp((y0 + 3) as f32, (y0 + h - 5).max(y0 + 3) as f32);

            if let Some((lx, ly)) = prev {
                let fade = 0.25 + 0.75 * frac * frac;
                // Pass 1: Soft phosphor bloom halo slightly offset vertically
                canvas.aa_line_hd(lx, ly - 0.8, fx, fy - 0.8, trace_col, fade * 0.40);
                canvas.aa_line_hd(lx, ly + 0.8, fx, fy + 0.8, trace_col, fade * 0.40);
                // Pass 2: Razor-sharp glowing core beam
                canvas.aa_line_hd(lx, ly, fx, fy, if frac > 0.82 { core_hi } else { trace_col }, fade);
            }
            prev = Some((fx, fy));
        }

        // Bright glowing CRT beam spot at leading edge!
        if let Some((lx, ly)) = prev {
            canvas.radial_glow_hd(lx as i32, ly as i32, 14, 7, trace_col, 0.55);
            canvas.fill_sphere_hd(lx as i32, ly as i32, 1.8, core_hi, rgb(255, 255, 255), trace_col, None);
        }

        // Metallic CRT bezel frame
        let bdr = if self.bpm > 120.0 {
            self.th.bad
        } else {
            rgb(64, 96, 92)
        };
        canvas.stroke_rect_hd(x0, y0, w, h, bdr);
        canvas.stroke_rect_hd(x0 + 1, y0 + 1, w - 2, h - 2, HD_OUTLINE);

        // Crisp BPM header pill inside top-left of oscilloscope + Stress Meter bar top-right!
        let hdr_row = (y0 / 2) as usize;
        let state_ru = if self.bpm > 122.0 {
            "СКАЧОК ЛЖИ!"
        } else if self.bpm > 96.0 {
            "НЕРВНИЧАЕТ"
        } else {
            "СПОКОЕН"
        };
        let label = format!(" ЭКГ: ♥ {:>3.0} УД/М · {} ", self.bpm, state_ru);
        canvas.put_pill((x0 / 2 + 1).max(0) as usize, hdr_row, &label, self.th.bg, trace_col, true);

        // Live Stress Meter Bar tucked neatly at bottom edge of oscilloscope
        let sbar_w = (w * 36 / 100).clamp(24, 96);
        let sbar_x = x0 + w - sbar_w - 4;
        let sbar_y = y0 + h - 4;
        draw_bar_hd(
            canvas,
            sbar_x,
            sbar_y,
            sbar_w,
            2,
            self.stress_frac(),
            self.th.good,
            self.th.bad,
            rgb(16, 28, 26),
            None,
        );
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

    fn set_lang(&mut self, lang: Lang) {
        self.lang = lang;
    }

    fn supports_ascii_3d(&self) -> bool {
        true
    }

    fn on_hit(&mut self, action: HitAction, sfx: &mut Sfx) {
        match action {
            HitAction::Key(k) => self.on_key(k, sfx),
            HitAction::Custom(c) => match c {
                1..=3 => {
                    if self.phase == Phase::Playing {
                        let idx = (c - 1) as usize;
                        if self.selected_clue == idx {
                            self.execute_interrogation(sfx);
                        } else {
                            self.selected_clue = idx;
                            sfx.play(SfxKind::Select);
                        }
                    }
                }
                10 => match self.phase {
                    Phase::Start => {
                        self.phase = Phase::Playing;
                        self.ever_played = true;
                        sfx.play(SfxKind::Confirm);
                    }
                    Phase::Playing => {
                        self.tactic = Tactic::Soft;
                        self.execute_interrogation(sfx);
                    }
                    Phase::Victory | Phase::GameOver => {
                        self.restart();
                        sfx.play(SfxKind::Confirm);
                    }
                },
                11 => match self.phase {
                    Phase::Start => {
                        self.phase = Phase::Playing;
                        self.ever_played = true;
                        sfx.play(SfxKind::Confirm);
                    }
                    Phase::Playing => {
                        self.tactic = Tactic::Press;
                        self.execute_interrogation(sfx);
                    }
                    Phase::Victory | Phase::GameOver => {
                        self.restart();
                        sfx.play(SfxKind::Confirm);
                    }
                },
                12 => {
                    self.dossier_open = !self.dossier_open;
                    sfx.play(SfxKind::Select);
                }
                13 => match self.phase {
                    Phase::Start => {
                        self.phase = Phase::Playing;
                        self.ever_played = true;
                        sfx.play(SfxKind::Confirm);
                    }
                    Phase::Playing => {
                        // If a contradiction was already caught on polygraph, auto-target it for verdict!
                        let stg = self.current_stage();
                        if let Some((li, _)) = stg
                            .clues
                            .iter()
                            .enumerate()
                            .find(|&(i, cl)| self.probed_this_stage[i] && cl.is_lie_key)
                        {
                            self.selected_clue = li;
                            self.tactic = Tactic::Press;
                        }
                        self.execute_interrogation(sfx);
                    }
                    Phase::Victory | Phase::GameOver => {
                        self.restart();
                        sfx.play(SfxKind::Confirm);
                    }
                },
                _ => {}
            },
            HitAction::Cell(_, _) => {}
        }
    }

    fn on_key(&mut self, key: Key, sfx: &mut Sfx) {
        if handle_zoom_key(&mut self.target_zoom, key) {
            return;
        }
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
                Key::Tab => {
                    self.dossier_open = !self.dossier_open;
                    sfx.play(SfxKind::Select);
                }
                _ => {}
            },
        }
    }

    fn step(&mut self, dt: f32, _sfx: &mut Sfx) {
        self.t += dt;
        step_zoom(&mut self.zoom, self.target_zoom, dt);
        self.particles.step(dt);
        self.popups.step(dt);

        self.recoil_timer = (self.recoil_timer - dt).max(0.0);
        self.verdict_timer = (self.verdict_timer - dt).max(0.0);

        if self.stress_timer > 0.0 {
            self.stress_timer = (self.stress_timer - dt).max(0.0);
        } else {
            self.target_bpm = 74.0 + (self.t * 0.9).sin() * 2.5;
        }
        self.bpm += (self.target_bpm - self.bpm) * (dt * 3.8).min(1.0);

        self.ecg_sample_acc += dt;
        while self.ecg_sample_acc >= 0.025 {
            self.ecg_sample_acc -= 0.025;
            self.advance_ecg_sample(0.025);
        }
    }

    fn render(&self, canvas: &mut PixelCanvas) {
        let noir_top = lerp_rgb(self.th.bg, rgb(15, 13, 18), 0.78);
        let noir_bot = lerp_rgb(self.th.bg, rgb(9, 9, 14), 0.84);
        canvas.clear_grad_v(noir_top, noir_bot);

        let stage = Stage::compute(canvas.w, canvas.h);
        let margin_x = (canvas.w / 32).clamp(2, 6);
        let usable_w = canvas.w.saturating_sub(margin_x * 2);

        // Vertical layout: Top (32/64-bit HD Portrait + Phosphor ECG + Structured Dossier) & Bottom (3 Evidence Cards)
        let card_rows = (stage.cell_h * 27 / 100).clamp(5, 10);
        let cards_row0 = stage.bot_row.saturating_sub(card_rows);
        let top_rows = cards_row0.saturating_sub(stage.top_row + 1).max(6);

        // Left column: 32/64-bit Chiaroscuro HD Suspect Portrait (`draw_hd_noir_portrait`)!
        let left_cols = (usable_w * 34 / 100).clamp(24, 92);
        let right_col0 = margin_x + left_cols + 2;
        let right_cols = usable_w.saturating_sub(left_cols + 2).max(28);

        let case = self.current_case();
        let stress = self.stress_frac();
        let recoil_hd = if self.recoil_timer > 0.0 {
            ((self.recoil_timer * 28.0).sin() * 4.0).round() as i32
        } else {
            0
        };

        let port_x_hd = (margin_x * 2) as i32 + 2 + recoil_hd;
        let port_y_hd = stage.hd_y0 + 1;
        let port_w_hd = ((left_cols * 2) as i32 - 4).max(20);
        let port_h_hd = ((top_rows * 2) as i32 - 4).max(18);

        draw_hd_noir_portrait(
            canvas,
            port_x_hd,
            port_y_hd,
            port_w_hd,
            port_h_hd,
            case.style,
            stress,
            self.t,
        );

        // Double beveled noir brass/crimson portrait frame + overhead lamp specular rim
        let frame_c = if self.bpm > 120.0 { self.th.bad } else { self.th.accent };
        canvas.stroke_rect_hd(port_x_hd - 1, port_y_hd - 1, port_w_hd + 2, port_h_hd + 2, frame_c);
        canvas.stroke_rect_hd(port_x_hd - 2, port_y_hd - 2, port_w_hd + 4, port_h_hd + 4, HD_OUTLINE);

        // Case file tag pinned at top-left of portrait
        canvas.put_pill(
            margin_x + 2,
            stage.top_row,
            case.code,
            self.th.bg,
            rgb(198, 162, 84),
            true,
        );

        // Dramatic stamped verdict overlay across bottom of portrait when triggered!
        if self.verdict_timer > 0.05 && !self.verdict_text.is_empty() {
            let stamp_r = ((port_y_hd + port_h_hd - 4) / 2).max(stage.top_row as i32 + 2) as usize;
            let slen = self.verdict_text.chars().count() + 4;
            let sx = margin_x + left_cols.saturating_sub(slen) / 2;
            canvas.put_pill(sx, stamp_r, &format!(" {} ", self.verdict_text), self.th.bg, self.verdict_col, true);
        }

        // Suspect nameplate cleanly beneath portrait
        let name_r = ((port_y_hd + port_h_hd + 1) / 2).min(cards_row0.saturating_sub(1) as i32).max(0) as usize;
        canvas.put_text_centered(
            margin_x,
            left_cols,
            name_r,
            &format!("{}  ·  {}", case.suspect, case.case_title),
            self.th.gold,
            None,
            true,
        );

        // Right-Top: Razor-sharp `aa_line_hd` Phosphor ECG Oscilloscope!
        let ecg_rows = (top_rows * 36 / 100).clamp(5, 13);
        let ecg_x_hd = (right_col0 * 2) as i32;
        let ecg_y_hd = stage.hd_y0 + 1;
        let ecg_w_hd = (right_cols * 2) as i32;
        let ecg_h_hd = (ecg_rows * 2).saturating_sub(1) as i32;
        self.render_ecg_oscilloscope(canvas, ecg_x_hd, ecg_y_hd, ecg_w_hd, ecg_h_hd);

        // Right-Middle: Rich Structured Dossier + Testimony (ZERO empty space!)
        let mid_r0 = stage.top_row + ecg_rows;
        let mid_h = top_rows.saturating_sub(ecg_rows).max(6);
        let panel_bg = lerp_rgb(self.th.bg2, self.th.panel, 0.78);

        let split_right = right_cols >= 64;
        let (stmt_col0, stmt_w, doss_col0, doss_w) = if split_right {
            let sw = (right_cols * 54 / 100).max(32);
            let dw = right_cols.saturating_sub(sw + 1);
            (right_col0, sw, right_col0 + sw + 1, dw)
        } else {
            (right_col0, right_cols, 0, 0)
        };

        // Panel A: Suspect Testimony + Alibi Contradiction Highlight + Interrogation Tactic Switcher
        canvas.draw_panel(
            stmt_col0,
            mid_r0,
            stmt_w,
            mid_h,
            panel_bg,
            if self.bpm > 120.0 { self.th.bad } else { self.th.border },
            Some(("ПОКАЗАНИЯ И ТАКТИКА", self.th.accent)),
            false,
        );

        let wrapped = wrap_text(&self.reply_ru, stmt_w.saturating_sub(4));
        let max_stmt_lines = mid_h.saturating_sub(5).max(1);
        for (i, line) in wrapped.iter().take(max_stmt_lines).enumerate() {
            canvas.put_text_clipped(
                stmt_col0 + 2,
                mid_r0 + 1 + i,
                stmt_w.saturating_sub(4),
                line,
                self.th.text,
                Some(panel_bg),
                i == 0,
            );
        }

        // Highlight discovered alibi contradiction right inside testimony panel!
        let stg = self.current_stage();
        let found_lie = stg
            .clues
            .iter()
            .enumerate()
            .find(|&(i, c)| self.probed_this_stage[i] && c.is_lie_key);
        if mid_h >= 7 {
            let hint_r = mid_r0 + mid_h - 4;
            if let Some((li, lclue)) = found_lie {
                let alert = format!("⚡ ПРОТИВОРЕЧИЕ [{}]: {} — жми [ДАВИТЬ]!", li + 1, lclue.title);
                canvas.put_text_clipped(stmt_col0 + 2, hint_r, stmt_w.saturating_sub(4), &alert, self.th.bad, Some(panel_bg), true);
            } else {
                let stress_lbl = format!(
                    "Стресс: {:>3.0}% · Алиби: {}/2 · Доверие: {}/3",
                    stress * 100.0,
                    self.stage_idx + 1,
                    self.patience
                );
                canvas.put_text_clipped(stmt_col0 + 2, hint_r, stmt_w.saturating_sub(4), &stress_lbl, self.th.muted, Some(panel_bg), false);
            }
        }

        // Tactic switcher pills cleanly on bottom row of Testimony panel
        if mid_h >= 5 {
            let tac_r = mid_r0 + mid_h - 2;
            let soft_on = self.tactic == Tactic::Soft;
            let press_on = self.tactic == Tactic::Press;
            let mut cx = stmt_col0 + 2;
            let w1 = canvas.put_pill(
                cx,
                tac_r,
                if soft_on { "▸ МЯГКО: тест ЭКГ" } else { "МЯГКО: тест ЭКГ" },
                if soft_on { self.th.bg } else { self.th.muted },
                if soft_on { self.th.accent2 } else { self.th.bg2 },
                soft_on,
            );
            cx += w1 + 2;
            if cx + 16 < stmt_col0 + stmt_w {
                canvas.put_pill(
                    cx,
                    tac_r,
                    if press_on { "▸ ДАВИТЬ: обвинить!" } else { "ДАВИТЬ: обвинить!" },
                    if press_on { self.th.bg } else { self.th.muted },
                    if press_on { self.th.bad } else { self.th.bg2 },
                    press_on,
                );
            }
        }

        // Panel B: Structured Suspect Dossier & Case Timeline (fills the right-hand space with noir depth!)
        if split_right && doss_w >= 24 {
            canvas.draw_panel(
                doss_col0,
                mid_r0,
                doss_w,
                mid_h,
                panel_bg,
                self.th.border,
                Some(("ДОСЬЕ И ХРОНОЛОГИЯ", self.th.gold)),
                false,
            );
            let inner_dw = doss_w.saturating_sub(4);
            let mut r = mid_r0 + 1;
            let lim_r = mid_r0 + mid_h - 1;

            if r < lim_r {
                canvas.put_text_clipped(doss_col0 + 2, r, inner_dw, &format!("Фигурант: {}", case.suspect), self.th.gold, Some(panel_bg), true);
                r += 1;
            }
            if r < lim_r {
                canvas.put_text_clipped(doss_col0 + 2, r, inner_dw, case.role, self.th.muted, Some(panel_bg), false);
                r += 1;
            }
            if r < lim_r {
                canvas.put_text_clipped(
                    doss_col0 + 2,
                    r,
                    inner_dw,
                    &format!("Место: {} ({})", case.location, case.crime_time),
                    self.th.accent2,
                    Some(panel_bg),
                    false,
                );
                r += 1;
            }
            if r + 1 < lim_r {
                r += 1;
                canvas.put_text_clipped(doss_col0 + 2, r, inner_dw, "ХРОНОЛОГИЯ СОБЫТИЙ:", self.th.accent, Some(panel_bg), true);
                r += 1;
                for (ti, ev) in case.timeline.iter().enumerate() {
                    if r >= lim_r {
                        break;
                    }
                    let col = if ti == 1 { self.th.warn } else { self.th.text };
                    canvas.put_text_clipped(doss_col0 + 2, r, inner_dw, &format!("• {}", ev), col, Some(panel_bg), ti == 1);
                    r += 1;
                }
            }
            // Alibi progress checklist at bottom of dossier
            if r + 1 < lim_r {
                let al1 = if self.stage_idx >= 1 { "✓ Алиби 1 сломано" } else { "► Алиби 1 активно" };
                let al2 = if self.stage_idx >= 1 { "► Алиби 2 активно" } else { "○ Алиби 2 закрыто" };
                let c1 = if self.stage_idx >= 1 { self.th.good } else { self.th.warn };
                let c2 = if self.stage_idx >= 1 { self.th.warn } else { self.th.muted };
                canvas.put_text_clipped(doss_col0 + 2, lim_r - 2, inner_dw, al1, c1, Some(panel_bg), true);
                canvas.put_text_clipped(doss_col0 + 2, lim_r - 1, inner_dw, al2, c2, Some(panel_bg), self.stage_idx >= 1);
            }
        }

        // Bottom: 3 Rich Russian Clue Evidence Dossier Cards (`[1]`, `[2]`, `[3]`)
        let gap = 2usize;
        let cw = (usable_w.saturating_sub(gap * 2)) / 3;
        for (i, clue) in stg.clues.iter().enumerate() {
            let cx = margin_x + i * (cw + gap);
            let sel = i == self.selected_clue;
            let probed = self.probed_this_stage[i];
            let is_lie_exposed = probed && clue.is_lie_key;
            let card_bg = if is_lie_exposed {
                lerp_rgb(self.th.panel, self.th.bad, 0.16)
            } else if sel {
                lerp_rgb(self.th.panel, self.th.accent, 0.14)
            } else {
                self.th.bg2
            };
            let bdr = if is_lie_exposed {
                self.th.bad
            } else if sel {
                if self.tactic == Tactic::Press { self.th.bad } else { self.th.gold }
            } else if probed {
                self.th.accent2
            } else {
                self.th.border
            };

            if sel || is_lie_exposed {
                canvas.draw_focus_panel(cx, cards_row0, cw, card_rows, card_bg, bdr);
            } else {
                canvas.draw_panel(cx, cards_row0, cw, card_rows, card_bg, bdr, None, false);
            }

            let used = canvas.put_pill(cx + 2, cards_row0 + 1, &format!("{}", i + 1), self.th.bg, bdr, true);
            let tag_str = format!("[{}] {}", clue.tag, clue.title);
            canvas.put_text_clipped(
                cx + 2 + used + 1,
                cards_row0 + 1,
                cw.saturating_sub(used + 5),
                &tag_str,
                if sel { self.th.gold } else { self.th.text },
                Some(card_bg),
                true,
            );

            let det_lines = wrap_text(clue.detail, cw.saturating_sub(4));
            for (li, dl) in det_lines.iter().take(card_rows.saturating_sub(4).max(1)).enumerate() {
                canvas.put_text_clipped(
                    cx + 2,
                    cards_row0 + 2 + li,
                    cw.saturating_sub(4),
                    dl,
                    if sel { self.th.text } else { self.th.muted },
                    Some(card_bg),
                    false,
                );
            }

            if card_rows >= 5 {
                let footer_r = cards_row0 + card_rows - 2;
                if probed {
                    let tag = if clue.is_lie_key {
                        "♥ СКАЧОК ЭКГ · ПРОТИВОРЕЧИЕ!"
                    } else {
                        "♥ Пульс ровный · Алиби чисто"
                    };
                    let tcol = if clue.is_lie_key { self.th.bad } else { self.th.good };
                    canvas.put_text_clipped(cx + 2, footer_r, cw.saturating_sub(4), tag, tcol, Some(card_bg), clue.is_lie_key);
                } else {
                    canvas.put_text_clipped(
                        cx + 2,
                        footer_r,
                        cw.saturating_sub(4),
                        "○ Не проверено на полиграфе",
                        scale_rgb(self.th.muted, 0.72),
                        Some(card_bg),
                        false,
                    );
                }
            }
        }

        self.particles.render(canvas);
        self.popups.render(canvas);

        // Top stats + live banner + bottom action buttons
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
                "ПОЛИГРАФ ЭКГ",
                pulse,
            );
            draw_start_card(
                canvas,
                &self.th,
                "BUREAU OF ASH",
                "Раскрой 6 нуарных дел: следи за полиграфом ЭКГ и ломай ложные алиби!",
                &[
                    ("♥", self.th.bad, "На лжи ЭКГ взлетает 74 → 138 УД/М и выступает пот"),
                    ("↑↓", self.th.accent2, "МЯГКО — безопасный тест ЭКГ; ДАВИТЬ — обвинение!"),
                    ("1-3", self.th.gold, "Сверяй досье и хронологию с 3 уликами внизу"),
                ],
                &[
                    ("←→ / 1-3", "Выбрать улику из досье"),
                    ("↑ / ↓", "Переключить тактику: МЯГКО (тест) / ДАВИТЬ (удар)"),
                    ("Space / Enter", "Задать вопрос / Предъявить обвинение"),
                ],
                self.t,
            );
        } else if self.phase == Phase::GameOver || self.phase == Phase::Victory {
            let won = self.phase == Phase::Victory;
            draw_gameover_card(
                canvas,
                &self.th,
                if won { "ВСЕ 6 ДЕЛ РАСКРЫТЫ!" } else { "ДОПРОС СОРВАН" },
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
                Some(((port_x_hd + port_w_hd / 2) / 2, port_y_hd + port_h_hd / 2)),
                self.t,
            );
        }

        if self.help_open {
            draw_help_card(
                canvas,
                &self.th,
                "ПРАВИЛА: THE BUREAU OF ASH",
                &[
                    "• Изучи показания, досье с хронологией справа и 3 карточки улик внизу.",
                    "• Выбери улику [1-3 / ←→] и переключи тактику [↑ / ↓]:",
                    "  — [МЯГКО]: безопасная проверка. На лжи осциллограф ЭКГ взлетит до 138!",
                    "  — [ДАВИТЬ]: прямое обвинение! Ломает алиби, но промах тратит 1 сердечко.",
                    "• Прямое обвинение без теста ЭКГ даёт бонус +480 очков!",
                    "• Раскрой все 6 дел (по 2 этапа алиби в каждом), чтобы победить!",
                ],
            );
        }
    }

    fn render_scene(&self, scene: &mut AsciiScene) {
        scene.bg = rgb(10, 9, 14);
        let stress = self.stress_frac();

        // 1. Atmospheric 3D Noir Interrogation Desk (`Table3D::setup`)
        let lamp_col = if self.bpm > 120.0 {
            rgb(252, 146, 112)
        } else {
            rgb(252, 202, 114)
        };
        Table3D::setup(
            scene,
            self.th,
            rgb(44, 34, 28),
            rgb(84, 58, 40),
            lamp_col,
            8,
            4,
        );
        scene.camera.zoom = self.zoom;
        scene.camera.target_zoom = self.target_zoom;
        scene.camera.pitch = 0.62;
        scene.camera.target = Vec3::new(0.0, 0.72, -0.35);

        // Single swinging warm overhead interrogation lamp (`PointLight` + `GlowQuad`)!
        let swing = (self.t * 1.15).sin() * 0.62;
        let lamp_pos = Vec3::new(swing, 3.65, -0.35);
        scene.light_rig.key_dir = Vec3::new(-0.28 + swing * 0.16, 0.88, 0.34).normalize();
        scene.light_rig.key_color = lamp_col;
        scene.light_rig.shadow_tint = rgb(22, 14, 18);
        scene.add_light(PointLight {
            pos: lamp_pos,
            color: lamp_col,
            radius: 11.0,
            intensity: 1.85,
        });
        scene.emit_world_glow(lamp_pos, 2.3, lamp_col, 0.34);
        scene.emit_world_glow(Vec3::new(swing * 0.45, 0.18, -0.30), 3.6, lamp_col, 0.18);

        // Lamp cord & hanging industrial shade
        emit_3d_line(
            scene,
            Vec3::new(0.0, 5.2, -0.35),
            lamp_pos.add(Vec3::new(0.0, 0.28, 0.0)),
            6,
            b'|',
            rgb(112, 104, 96),
            0.72,
            210,
        );
        let shade = mesh_box(0.85, 0.26, 0.85, 2, rgb(76, 66, 58), MaterialRamp::Metal, 0.14);
        scene.emit_mesh(&shade, lamp_pos.add(Vec3::new(0.0, 0.14, 0.0)), 0.0, 1.0, 0.76, None);
        emit_3d_glyph(scene, lamp_pos.add(Vec3::new(0.0, -0.06, 0.0)), b'@', rgb(255, 246, 206), 1.2, 255, 0.15);

        // Dark noir back interrogation room wall with venetian shadow slats & flanking columns
        for gx in -9..=9 {
            let x = gx as f32 * 0.62;
            for gy in 0..7 {
                let y = gy as f32 * 0.56;
                let blind = gy == 2 || gy == 3 || gy == 4;
                let lit_slat = blind && (gx + gy) % 2 == 0;
                scene.emit_world_cell(WorldCell {
                    pos: Vec3::new(x, y, -3.55),
                    normal: Vec3::new(0.0, 0.12, 0.99).normalize(),
                    base_color: if lit_slat {
                        rgb(92, 82, 96)
                    } else {
                        rgb(46, 42, 54)
                    },
                    ramp: MaterialRamp::Masonry,
                    emissive: if lit_slat { 0.18 } else { 0.06 },
                    glyph_override: None,
                    scale_mul: 0.96,
                });
            }
        }
        // 3D Polygraph CRT Monitor Chassis seated on right half of desk
        let crt_housing = mesh_box(1.5, 0.95, 0.85, 3, rgb(64, 76, 82), MaterialRamp::Metal, 0.16);
        scene.emit_mesh(&crt_housing, Vec3::new(3.25, 0.52, -0.35), -0.35, 1.0, 0.80, None);
        // Brass desk lamp & ashtray prop on left-center desk
        let prop_box = mesh_box(0.55, 0.24, 0.55, 2, rgb(168, 128, 72), MaterialRamp::Metal, 0.24);
        scene.emit_mesh(&prop_box, Vec3::new(-2.1, 0.14, -0.55), 0.25, 1.0, 0.76, None);

        // 2. Shadowed Suspect (`mesh_humanoid`) Seated Across the Desk!
        let case = self.current_case();
        let recoil_x = if self.recoil_timer > 0.0 {
            (self.recoil_timer * 28.0).sin() * 0.28
        } else {
            0.0
        };
        let susp_pos = Vec3::new(recoil_x - 0.85, 0.12, -2.10);
        let coat_col = match case.style % 5 {
            0 => rgb(118, 108, 102), // Crow trenchcoat
            1 => rgb(168, 62, 78),   // Varga crimson gala
            2 => rgb(116, 102, 84),  // Blake archivist tweed
            3 => rgb(88, 98, 122),   // Silva pinstripe
            _ => rgb(98, 106, 118),  // Grey inspector coat
        };
        let face_col = if self.bpm > 120.0 {
            rgb(236, 162, 146)
        } else {
            rgb(212, 186, 162)
        };
        scene.add_shadow(ShadowCaster {
            pos: Vec3::new(susp_pos.x, 0.0, susp_pos.z + 0.35),
            radius: 0.95,
            height: 2.2,
        });
        let suspect_mesh = mesh_humanoid(self.t * 0.14 + stress * 1.1, coat_col, face_col);
        scene.emit_mesh(&suspect_mesh, susp_pos, 0.05, 1.12, 0.88, None);
        // Noir fedora brim ring on suspect's head
        emit_3d_ring(scene, susp_pos.add(Vec3::new(0.0, 1.82, 0.0)), 0.44, 0.38, 14, b'=', rgb(64, 58, 68), 0.82, 240);
        // Curling cigarette smoke wisps drifting up into the overhead light cone
        for k in 0..12 {
            let f = (self.t * 0.45 + k as f32 * 0.083) % 1.0;
            let sp = susp_pos.add(Vec3::new(
                0.35 + (f * 5.0 + self.t * 1.4).sin() * 0.22,
                1.35 + f * 1.65,
                0.28,
            ));
            emit_3d_glyph(
                scene,
                sp,
                if f < 0.5 { b'~' } else { b'.' },
                rgb(176, 182, 198),
                0.76 + f * 0.3,
                ((1.0 - f) * 180.0) as u8,
                0.10,
            );
        }
        if self.bpm > 115.0 {
            scene.emit_world_glow(susp_pos.add(Vec3::new(0.0, 1.65, 0.0)), 1.5, rgb(248, 86, 98), 0.28);
        }

        // 3. Real-Time 3D ASCII Polygraph / ECG Waveform Ribbon above Desk!
        let trace_col = if self.bpm > 120.0 {
            rgb(252, 86, 102)
        } else if self.bpm > 96.0 {
            rgb(248, 192, 78)
        } else {
            rgb(96, 246, 164)
        };
        let ecg_x0 = -0.35f32;
        let ecg_w = 4.65f32;
        let ecg_y0 = 1.65f32;
        let ecg_z = -0.75f32;
        // Faint oscilloscope baseline
        emit_3d_line(
            scene,
            Vec3::new(ecg_x0, ecg_y0, ecg_z),
            Vec3::new(ecg_x0 + ecg_w, ecg_y0, ecg_z),
            20,
            b'.',
            rgb(34, 72, 62),
            0.65,
            130,
        );
        let samples = 56usize;
        let mut lead_pos = Vec3::new(ecg_x0 + ecg_w, ecg_y0, ecg_z);
        for i in 0..samples {
            let frac = i as f32 / (samples - 1) as f32;
            let si = ((frac * (ECG_LEN - 1) as f32).round() as usize).min(ECG_LEN - 1);
            let val = self.ecg[(self.ecg_head + si) % ECG_LEN];
            let px = ecg_x0 + frac * ecg_w;
            let py = ecg_y0 + val * 0.85;
            let p = Vec3::new(px, py, ecg_z);
            lead_pos = p;
            let ch = if val.abs() > 0.55 {
                b'^'
            } else if val > 0.14 {
                b'/'
            } else if val < -0.14 {
                b'\\'
            } else {
                b'-'
            };
            let col = if frac > 0.84 {
                lerp_rgb(trace_col, rgb(252, 255, 248), 0.55)
            } else {
                trace_col
            };
            let alpha = (95.0 + frac * 160.0) as u8;
            emit_3d_glyph(scene, p, ch, col, 0.92, alpha, 0.16);
        }
        scene.add_light(PointLight {
            pos: lead_pos,
            color: trace_col,
            radius: 3.4,
            intensity: 1.2,
        });
        scene.emit_world_glow(lead_pos, 1.3, trace_col, 0.36);

        // 4. 3D Dossier Stack (`mesh_box`) & 3 Physical Evidence Props on Desk!
        let dos_pos = Vec3::new(-3.2, 0.24, 0.55);
        let dos_col = if self.dossier_open { rgb(246, 206, 118) } else { rgb(198, 168, 116) };
        let dos_a = mesh_box(1.15, 0.20, 0.90, 3, dos_col, MaterialRamp::Cloth, if self.dossier_open { 0.45 } else { 0.16 });
        let dos_b = mesh_box(1.05, 0.18, 0.82, 2, rgb(224, 198, 146), MaterialRamp::Cloth, 0.18);
        scene.emit_mesh(&dos_a, dos_pos, 0.12, 1.0, 0.78, None);
        scene.emit_mesh(&dos_b, dos_pos.add(Vec3::new(0.05, 0.20, -0.04)), -0.18, 1.0, 0.76, None);
        if self.dossier_open {
            scene.emit_world_glow(dos_pos.add(Vec3::new(0.0, 0.25, 0.0)), 1.6, self.th.gold, 0.28);
        }

        // 3 Evidence clue markers laid across front of desk
        let stg = self.current_stage();
        for (i, clue) in stg.clues.iter().enumerate() {
            let ex = -1.6 + i as f32 * 1.7;
            let ep = Vec3::new(ex, 0.18, 1.25);
            let sel = i == self.selected_clue;
            let probed = self.probed_this_stage[i];
            let lie_hit = probed && clue.is_lie_key;
            let ecol = if lie_hit {
                self.th.bad
            } else if sel {
                self.th.gold
            } else if probed {
                self.th.accent2
            } else {
                rgb(138, 132, 124)
            };
            let tok = mesh_box(0.68, 0.16, 0.52, 2, ecol, MaterialRamp::Cloth, if sel || lie_hit { 0.52 } else { 0.18 });
            scene.emit_mesh(&tok, ep, (i as f32 - 1.0) * 0.08, 1.0, 0.74, None);
            if sel || lie_hit {
                scene.emit_world_glow(ep.add(Vec3::new(0.0, 0.12, 0.0)), 1.2, ecol, 0.28);
            }
        }

        // 5. Bilingual Suspicion / Trust / Case HUD
        let state_lbl = if self.bpm > 122.0 {
            tr(self.lang, "СКАЧОК ЛЖИ!", "LIE SPIKE!")
        } else if self.bpm > 96.0 {
            tr(self.lang, "НЕРВНИЧАЕТ", "NERVOUS")
        } else {
            tr(self.lang, "СПОКОЕН", "CALM")
        };
        let top_center = format!(
            "{} {}/{} · {} {}/2 · ♥ {:.0} BPM · {}",
            tr(self.lang, "ДЕЛО", "CASE"),
            self.case_idx + 1,
            CASES.len(),
            tr(self.lang, "АЛИБИ", "ALIBI"),
            self.stage_idx + 1,
            self.bpm,
            state_lbl
        );
        let top_right = format!(
            "{} {}/3 · {} {}",
            tr(self.lang, "ДОВЕРИЕ", "TRUST"),
            self.patience,
            tr(self.lang, "СЧЁТ", "SCORE"),
            fmt_num(self.score)
        );
        CardHud::top_bar(scene, self.th, "BUREAU OF ASH", top_center, top_right);

        // Upper-left Testimony + Suspicion Stress Gauge Card
        let (code_en, susp_en, title_en, tl_en) = Self::case_en_meta(self.case_idx);
        let susp_name = if self.lang == Lang::Ru { case.suspect } else { susp_en };
        let case_title = if self.lang == Lang::Ru { case.case_title } else { title_en };
        let case_code = if self.lang == Lang::Ru { case.code } else { code_en };
        let testimony = if self.lang == Lang::Ru {
            self.reply_ru.clone()
        } else {
            Self::stage_en_statement(self.case_idx, self.stage_idx).into()
        };

        scene.hud_box(HudBox {
            x: 0.015,
            y: 0.092,
            w: 0.485,
            h: 0.145,
            bg: self.th.panel,
            border: Some(if self.bpm > 120.0 { self.th.bad } else { self.th.accent }),
            alpha: 0.88,
            radius: 6.0,
        });
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.114,
            text: format!("{} · {} — {}", case_code, susp_name, case_title),
            color: self.th.gold,
            size: 12.0,
            bold: true,
            align: HudAlign::Left,
        });
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.150,
            text: testimony,
            color: self.th.text,
            size: 11.5,
            bold: false,
            align: HudAlign::Left,
        });
        scene.hud_text(HudText {
            x: 0.028,
            y: 0.192,
            text: format!(
                "{}: {:>3.0}% · {}",
                tr(self.lang, "ПОДОЗРЕНИЕ / ЭКГ", "SUSPICION / ECG"),
                stress * 100.0,
                match self.tactic {
                    Tactic::Soft => tr(self.lang, "Режим: ВОПРОС (ЭКГ)", "Mode: QUESTION (ECG)"),
                    Tactic::Press => tr(self.lang, "Режим: ДАВИТЬ!", "Mode: PRESSURE!"),
                }
            ),
            color: trace_col,
            size: 11.0,
            bold: self.bpm > 120.0,
            align: HudAlign::Left,
        });
        draw_hud_bar(scene, 0.028, 0.212, 0.458, 0.012, stress, trace_col, rgb(16, 22, 24));

        // Upper-right Case File & Timeline Comparison Card (highlights brightly when Compare File active!)
        scene.hud_box(HudBox {
            x: 0.512,
            y: 0.092,
            w: 0.473,
            h: 0.145,
            bg: if self.dossier_open {
                lerp_rgb(self.th.panel, self.th.gold, 0.15)
            } else {
                self.th.panel
            },
            border: Some(if self.dossier_open { self.th.gold } else { self.th.border }),
            alpha: 0.88,
            radius: 6.0,
        });
        scene.hud_text(HudText {
            x: 0.525,
            y: 0.114,
            text: if self.verdict_timer > 0.05 && !self.verdict_text.is_empty() {
                if self.lang == Lang::Ru {
                    format!("★ {}", self.verdict_text)
                } else if self.bpm > 120.0 {
                    "★ ECG SPIKE · CONTRADICTION!".into()
                } else {
                    "★ RECORD UPDATED".into()
                }
            } else {
                tr(self.lang, "ДОСЬЕ И ХРОНОЛОГИЯ [Tab]", "CASE DOSSIER & TIMELINE [Tab]").into()
            },
            color: if self.verdict_timer > 0.05 { self.verdict_col } else { self.th.gold },
            size: 12.0,
            bold: true,
            align: HudAlign::Left,
        });
        for ti in 0..3 {
            let line = if self.lang == Lang::Ru { case.timeline[ti] } else { tl_en[ti] };
            scene.hud_text(HudText {
                x: 0.525,
                y: 0.146 + ti as f32 * 0.028,
                text: format!("• {}", line),
                color: if ti == 1 || self.dossier_open { self.th.warn } else { self.th.text },
                size: 11.0,
                bold: ti == 1 && self.dossier_open,
                align: HudAlign::Left,
            });
        }
        scene.push_hit(HitRegion {
            x: 0.512,
            y: 0.092,
            w: 0.473,
            h: 0.145,
            action: HitAction::Custom(12),
            hover_label: Some(tr(self.lang, "Сверить дело", "Compare File").into()),
        });

        // 6. 3 Clickable Evidence / Clue Cards directly above bottom controls
        if self.phase == Phase::Playing && !self.help_open {
            for (i, clue) in stg.clues.iter().enumerate() {
                let cx = 0.018 + i as f32 * 0.326;
                let sel = i == self.selected_clue;
                let probed = self.probed_this_stage[i];
                let lie_hit = probed && clue.is_lie_key;
                let (tag_en, title_en, det_en) = Self::clue_en_copy(self.case_idx, self.stage_idx, i);
                let ctag = if self.lang == Lang::Ru { clue.tag } else { tag_en };
                let ctitle = if self.lang == Lang::Ru { clue.title } else { title_en };
                let cdet = if self.lang == Lang::Ru { clue.detail } else { det_en };

                let bdr = if lie_hit {
                    self.th.bad
                } else if sel {
                    self.th.gold
                } else if probed {
                    self.th.accent2
                } else {
                    self.th.border
                };
                scene.hud_box(HudBox {
                    x: cx,
                    y: 0.778,
                    w: 0.312,
                    h: 0.122,
                    bg: if lie_hit {
                        lerp_rgb(self.th.panel, self.th.bad, 0.20)
                    } else if sel {
                        lerp_rgb(self.th.panel, self.th.accent, 0.16)
                    } else {
                        self.th.bg2
                    },
                    border: Some(bdr),
                    alpha: 0.92,
                    radius: 6.0,
                });
                scene.hud_text(HudText {
                    x: cx + 0.012,
                    y: 0.802,
                    text: format!("[{}] {}: {}", i + 1, ctag, ctitle),
                    color: if sel { self.th.gold } else { self.th.text },
                    size: 11.5,
                    bold: true,
                    align: HudAlign::Left,
                });
                scene.hud_text(HudText {
                    x: cx + 0.012,
                    y: 0.838,
                    text: cdet.into(),
                    color: if sel { self.th.text } else { self.th.muted },
                    size: 10.5,
                    bold: false,
                    align: HudAlign::Left,
                });
                let foot = if lie_hit {
                    tr(self.lang, "♥ СКАЧОК ЭКГ · ПРОТИВОРЕЧИЕ!", "♥ ECG SPIKE · CONTRADICTION!")
                } else if probed {
                    tr(self.lang, "♥ Пульс ровный · Чисто", "♥ Steady pulse · Clean")
                } else {
                    tr(self.lang, "○ Не проверено", "○ Unprobed")
                };
                scene.hud_text(HudText {
                    x: cx + 0.012,
                    y: 0.876,
                    text: foot.into(),
                    color: if lie_hit { self.th.bad } else if probed { self.th.good } else { self.th.muted },
                    size: 10.5,
                    bold: lie_hit,
                    align: HudAlign::Left,
                });
                scene.push_hit(HitRegion {
                    x: cx,
                    y: 0.778,
                    w: 0.312,
                    h: 0.122,
                    action: HitAction::Custom(i as u32 + 1),
                    hover_label: Some(ctitle.into()),
                });
            }
        }

        // 7. Bottom Clickable Controls: Question / Pressure / Compare-File / Verdict + Zoom!
        let by = 0.915;
        let bh = 0.062;
        scene.hud_button(
            0.018,
            by,
            0.205,
            bh,
            tr(self.lang, "♥ Вопрос (ЭКГ)", "♥ Question (ECG)"),
            HitAction::Custom(10),
            self.th.accent2,
            self.tactic == Tactic::Soft,
        );
        scene.hud_button(
            0.233,
            by,
            0.205,
            bh,
            tr(self.lang, "⚡ Давить!", "⚡ Pressure!"),
            HitAction::Custom(11),
            self.th.bad,
            self.tactic == Tactic::Press,
        );
        scene.hud_button(
            0.448,
            by,
            0.215,
            bh,
            tr(self.lang, "▣ Сверить дело [Tab]", "▣ Compare File [Tab]"),
            HitAction::Custom(12),
            self.th.gold,
            self.dossier_open,
        );
        scene.hud_button(
            0.673,
            by,
            0.212,
            bh,
            tr(self.lang, "★ Вердикт [Space]", "★ Verdict [Space]"),
            HitAction::Custom(13),
            self.th.good,
            true,
        );
        scene.hud_button(0.896, by, 0.042, bh, "-", HitAction::Key(Key::ZoomOut), self.th.muted, false);
        scene.hud_button(0.942, by, 0.042, bh, "+", HitAction::Key(Key::ZoomIn), self.th.muted, false);

        // 8. Modals (Start / Victory / GameOver / Help)
        if self.phase == Phase::Start {
            let lines = vec![
                tr(self.lang, "• [1-3 / Клик] Выбери улику на столе и проверь на полиграфе ЭКГ", "• [1-3 / Click] Select a desk clue & test it on the live ECG polygraph").into(),
                tr(self.lang, "• На лжи пульс взлетает до 138 BPM — жми «Давить!» или «Вердикт»!", "• Lies spike BPM to 138 — hit Pressure or Verdict to crack the alibi!").into(),
                tr(self.lang, "• [Tab] Сверь хронологию в досье · Раскрой все 6 нуарных дел!", "• [Tab] Compare timeline dossier · Crack all 6 noir cases to win!").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                "BUREAU OF ASH",
                tr(self.lang, "3D нуарная комната допросов, живой полиграф ЭКГ и досье", "3D noir interrogation room, live ECG polygraph & case dossiers"),
                &lines,
                self.th.gold,
                tr(self.lang, "Начать допрос [Space]", "Begin Interrogation [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.phase == Phase::Victory || self.phase == Phase::GameOver {
            let won = self.phase == Phase::Victory;
            let subtitle = if self.lang == Lang::Ru {
                self.cause_ru.clone()
            } else if won {
                "All 6 Bureau of Ash cases solved and culprits brought to justice!".into()
            } else {
                format!("Defense lawyer halted the interrogation of {}!", susp_name)
            };
            let lines = vec![format!(
                "{}: {}/{} · {}: {} · {}: {}",
                tr(self.lang, "Дело", "Case"),
                self.case_idx + 1,
                CASES.len(),
                tr(self.lang, "Счёт", "Score"),
                fmt_num(self.score),
                tr(self.lang, "Рекорд", "Best"),
                fmt_num(self.best)
            )];
            draw_modal_card(
                scene,
                self.th,
                if won {
                    tr(self.lang, "ВСЕ 6 ДЕЛ РАСКРЫТЫ!", "ALL 6 CASES SOLVED!")
                } else {
                    tr(self.lang, "ДОПРОС СОРВАН", "INTERROGATION FAILED")
                },
                &subtitle,
                &lines,
                if won { self.th.gold } else { self.th.bad },
                tr(self.lang, "Новое расследование [Space]", "New Investigation [Space]"),
                HitAction::Key(Key::Space),
            );
        } else if self.help_open {
            let lines = vec![
                tr(self.lang, "• «Вопрос (ЭКГ)» проверяет улику безопасно; ложь даёт скачок ЭКГ >130 BPM.", "• Question (ECG) probes safely; lies spike the polygraph above 130 BPM.").into(),
                tr(self.lang, "• «Давить» / «Вердикт» ломает алиби (+480 без теста ЭКГ!), промах -1 доверие.", "• Pressure / Verdict cracks the alibi (+480 blind bonus!), miss costs 1 Trust.").into(),
                tr(self.lang, "• [+/-] Зум камеры · [Tab] Сверить хронологию досье.", "• [+/-] Camera zoom · [Tab] Compare timeline dossier.").into(),
            ];
            draw_modal_card(
                scene,
                self.th,
                tr(self.lang, "ПРАВИЛА: BUREAU OF ASH", "RULES: BUREAU OF ASH"),
                tr(self.lang, "Полиграф ЭКГ и перекрёстный допрос", "Polygraph ECG & cross-examination"),
                &lines,
                self.th.gold,
                tr(self.lang, "Закрыть [Esc]", "Close [Esc]"),
                HitAction::Key(Key::Esc),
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
