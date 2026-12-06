//! Catalog metadata for all 37 SRV Arcade V3 games:
//! - Unique hand-crafted 12×8 TrueColor pixel-art icons
//! - Rich, clear, multi-paragraph Russian descriptions & keycap controls
//! - Live 60 FPS animated hero key-art preview renderer for the Game Browser

use crate::engine::canvas::PixelCanvas;
use crate::engine::hd::{
    draw_hd_astronaut, draw_hd_bio_cell, draw_hd_cyber_roach, draw_hd_drone, draw_hd_freighter,
    draw_hd_gladiator, draw_hd_icon, draw_hd_noir_dealer, draw_hd_noir_portrait, draw_hd_rocket,
    draw_hd_runner, draw_hd_samurai, draw_hd_shotgun, draw_hd_soldier, draw_hd_space_enemy,
    draw_hd_starfighter, draw_hd_submarine, draw_hd_vampire_unit, draw_hd_worker, RunnerPose,
    SamuraiPose,
};
use crate::engine::kits::{draw_card, draw_die_px, draw_wheel_px, Card, Suit};
use crate::engine::sprite::{blit_sprite_centered, OUTLINE_DARK};
use crate::engine::{lerp_rgb, rgb, scale_rgb, Category, GameMeta, Rgb, Theme};

const PAL_CYAN: &[(char, Rgb)] = &[
    ('C', rgb(104, 214, 242)),
    ('W', rgb(244, 246, 250)),
    ('B', rgb(56, 118, 178)),
    ('G', rgb(242, 204, 108)),
    ('R', rgb(232, 98, 112)),
    ('M', rgb(214, 118, 224)),
    ('E', rgb(102, 212, 148)),
    ('D', rgb(38, 46, 62)),
    ('O', rgb(238, 158, 78)),
    ('K', rgb(28, 32, 44)),
];

pub const GAMES: &[GameMeta] = &[
    // =================== АРКАДА & ЭКШН (7) ===================
    GameMeta {
        slug: "cyber-runner",
        category: Category::Arcade,
        default_theme: "slate",
        title: "Cyber Runner",
        badge: "РАННЕР",
        short_hook: "Спринт по неоновой эстакаде, рывок и двойной прыжок",
        long_desc: &[
            "Скоростной забег по ночной эстакаде будущего с 3 жизнями и честными телеграфами.",
            "Перепрыгивай красные шипы двойным прыжком, проскальзывай под дронами и разбивай высокие стены плазма-рывком вправо.",
            "Собирай золотые кристаллы, раскручивай комбо-множитель и выдержи атаку босса-перехватчика!"
        ],
        controls: &[("Space / ↑", "Прыжок (×2)"), ("→", "Плазма-рывок"), ("↓", "Подкат / Спуск"), ("R", "Заново")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....CCCC....",
            "...CCWWCC...",
            "..CCWWWWCC..",
            "....CCCCGG..",
            "..CCBBBB....",
            "...CC..CC...",
            "..CC....CC..",
            "GGGGGGGGGGGG",
        ],
    },
    GameMeta {
        slug: "katana-zero",
        category: Category::Arcade,
        default_theme: "ronin-ink",
        title: "Katana ZERO",
        badge: "РОНИН",
        short_hook: "Дворик Ронина: 8-сторонний бег, слэш, рывок и Chronos",
        long_desc: &[
            "Флагманский 3D ASCII экшн про Ронина в лунном дворике перед готическим залом.",
            "Свободно двигайся во все 8 сторон (включая диагонали!), руби врагов и отбивай пули [Space / Клик].",
            "Делай неуязвимый рывок [Shift / Enter] за спину щитовикам и включай Chronos [X] для замедления времени!"
        ],
        controls: &[("WASD / Стрелки", "Бег 8 сторон"), ("Space / Клик", "Удар катаной"), ("Shift / Enter", "Рывок"), ("X", "Chronos ×0.3")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".....WWW....",
            "....WWWWW...",
            "..RRRWWWR...",
            "....RRRR..WW",
            "...RRRR.WW..",
            "..RR..WW....",
            "..R..WW.....",
            "DDDDDDDDDDDD",
        ],
    },
    GameMeta {
        slug: "geometry-dash",
        category: Category::Arcade,
        default_theme: "obsidian",
        title: "Geometry Dash",
        badge: "РИТМ",
        short_hook: "Ритм-платформер: куб, корабль, порталы и орбы",
        long_desc: &[
            "Чёткий ритм-платформер с крупным анимированным кубом и режимом гравитационного корабля.",
            "Прыгай по платформам и золотым орбам в воздухе, перелетай через порталы смены режима и избегай красных шипов.",
            "Проходи сектора от 0% до 100% — прогресс и количество попыток всегда перед глазами."
        ],
        controls: &[("Space / ↑", "Прыжок / Полёт"), ("R", "Быстрый рестарт")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "............",
            "..GGGGGG....",
            "..GKGGKG....",
            "..GGGGGG..R.",
            "..GKKKKG.RRR",
            "..GGGGGG.RRR",
            "BBBBBBBBBBBB",
            "DDDDDDDDDDDD",
        ],
    },
    GameMeta {
        slug: "space-blaster",
        category: Category::Arcade,
        default_theme: "arctic",
        title: "Space Blaster",
        badge: "ШУТЕР",
        short_hook: "Космошутер с ведомыми, Нова-лучом и Дредноутом",
        long_desc: &[
            "Классический вертикальный космошутер с крупным истребителем, авто-пушками и двумя ведомыми дронами.",
            "Лови усиления: тройной залп, самонаводящиеся ракеты и энергощит. Накопив 100% Нова-луча — жми [Space] и сжигай волну!",
            "Каждую волну тебя ждёт огромный многосекционный босс-Дредноут с разрушаемыми турелями."
        ],
        controls: &[("←→↑↓ / WASD", "Полёт"), ("Space", "Нова-луч / Залп"), ("X / C", "Ракеты"), ("1-3", "Строй")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".....WW.....",
            "....WWWW....",
            "...WWCCWW...",
            "..WWCCCCWW..",
            ".WWWWWWWWWW.",
            "WW.WW..WW.WW",
            "....O..O....",
            "....G..G....",
        ],
    },
    GameMeta {
        slug: "vampire-shell",
        category: Category::Arcade,
        default_theme: "noir",
        title: "Vampire Shell",
        badge: "ВЫЖИВАНИЕ",
        short_hook: "Horde Survivor в катакомбах: орбитали, молнии, драфт",
        long_desc: &[
            "Динамичный рогалик-выживач в духе Vampire Survivors: ты уклоняешься от орд монстров, пока твоё оружие автоматически косит врагов.",
            "Собирай кристаллы опыта и выбирай 1 из 3 крупных карточек улучшений: вращающиеся клинки, цепные молнии, ледяное кольцо и огненные шары.",
            "Продержись до прихода Жнеца и прокачай непобедимый билд!"
        ],
        controls: &[("WASD / ←→↑↓", "Движение"), ("Space", "Ударная волна"), ("1-3", "Выбор карты")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "..G......G..",
            "....MMMM....",
            "...MMWWMM...",
            "....MMMM....",
            "..C.MMMM.C..",
            "....M..M....",
            "..G......G..",
            "............",
        ],
    },
    GameMeta {
        slug: "typerunner-kinetic",
        category: Category::Arcade,
        default_theme: "slate",
        title: "Polarity Kinetic",
        badge: "IKARUGA",
        short_hook: "Полярный буллетхелл: поглощай пули своего цвета!",
        long_desc: &[
            "Тактический буллетхелл в духе культовой Ikaruga с двумя цветами щита: ГОЛУБОЙ и КОРАЛЛОВЫЙ.",
            "Пули ТВОЕГО цвета не наносят урона — ты поглощаешь их и заряжаешь мощнейший лазерный выброс! Переключай полярность одним нажатием [Space].",
            "Попадая по врагам противоположного цвета, ты наносишь двойной урон и копишь множитель."
        ],
        controls: &[("←→↑↓ / WASD", "Маневры"), ("Space", "Сменить цвет"), ("X / Enter", "Супер-луч")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".....CR.....",
            "....CCRR....",
            "...CCWWRR...",
            "..CCCWWWRR..",
            ".CCC....RRR.",
            "..CC....RR..",
            "....C..R....",
            "............",
        ],
    },
    GameMeta {
        slug: "sigkill-rootkit",
        category: Category::Arcade,
        default_theme: "obsidian",
        title: "SIGKILL // Rootkit",
        badge: "ВЗЛОМ",
        short_hook: "Кибер-взлом узлов сети под прицелом WATCHDOG",
        long_desc: &[
            "Аркадный взлом защищённой корпоративной сети: захватывай активные серверные узлы и обходи сканеры защиты.",
            "Перемещайся между узлами, активируй эксплойт-импульс [Space] для взлома ядра и прячься от красного луча WATCHDOG.",
            "С каждым взломанным сервером растёт награда и открываются новые защитные барьеры."
        ],
        controls: &[("←→↑↓ / WASD", "Узел сети"), ("Space / Enter", "Взлом / Импульс"), ("X", "Маскировка")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "..EE....EE..",
            ".EEEE..EEEE.",
            "..EE.CC.EE..",
            "....CCCC....",
            "....CWWC....",
            "..EE.CC.EE..",
            ".EEEE..EEEE.",
            "..EE....EE..",
        ],
    },

    // =================== РОГАЛИКИ & СТРАТЕГИИ (6) ===================
    GameMeta {
        slug: "depth-000",
        category: Category::Strategy,
        default_theme: "arctic",
        title: "DEPTH://000",
        badge: "РОГАЛИК",
        short_hook: "Глубоководный рогалик: бур, сонар, фонарь и кристаллы",
        long_desc: &[
            "Атмосферное погружение в тёмные подводные пещеры на батискафе с живым лучом прожектора.",
            "Бури породу, обходи облака метана и подводных хищников, подсвечивай скрытые жилы кристаллов акустическим сонаром [X].",
            "Найди шлюз спуска на следующую глубину раньше, чем закончится кислород!"
        ],
        controls: &[("←→↑↓ / WASD", "Плыть / Бурить"), ("Space", "Вспышка-факел"), ("X / C", "Сонар")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....BBBB....",
            "..BBBBBBBB..",
            ".BBBCCCCBBB.",
            ".BBCCWWCCBB.",
            ".BBBCCCCBBB.",
            "..BBBBBBBB..",
            "....G..G....",
            "............",
        ],
    },
    GameMeta {
        slug: "cargo-and-rust",
        category: Category::Strategy,
        default_theme: "warm",
        title: "Cargo & Rust",
        badge: "КОРАБЛЬ",
        short_hook: "Управление отсеками космолёта: пожары, O2 и ремонт",
        long_desc: &[
            "Тактический симулятор выживания космического грузовика в разрезе, вдохновлённый FTL.",
            "Переключайся между 4 отсеками корабля, туши пожары, латай пробоины обшивки и поддерживай уровень кислорода и реактора.",
            "Долети до следующей торговой станции и заработай кредиты на апгрейд систем!"
        ],
        controls: &[("← / → / 1-4", "Отсек"), ("Space", "Ремонт / Тушить"), ("X / C", "Сброс O2")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "............",
            "...OOOOOO...",
            ".OODDDDDDOO.",
            "OODCCOOCCDOO",
            "OODDDDDDDDOO",
            ".OODDDDDDOO.",
            "...OO..OO...",
            "............",
        ],
    },
    GameMeta {
        slug: "chrono-diff",
        category: Category::Strategy,
        default_theme: "slate",
        title: "CHRONO-DIFF",
        badge: "ПЕТЛЯ",
        short_hook: "Стелс-головоломка: создавай клонов из прошлых циклов",
        long_desc: &[
            "Умная стелс-головоломка про временные петли: каждое твоё действие записывается в хронологию.",
            "Нажми [Space], чтобы откатить время и создать призрачного клона, который в точности повторит твой прошлый маршрут — пусть он держит кнопку, пока ты проходишь через лазерную дверь!",
            "Избегай конусов зрения охранных дронов и доберись до терминала выхода."
        ],
        controls: &[("←→↑↓ / WASD", "Шаг"), ("Space", "Откат + Клон"), ("X", "Сброс петель")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "..CCCCCCCC..",
            "...CCWWCC...",
            "....CCCC....",
            ".....CC.....",
            "....MMMM....",
            "...MMWWMM...",
            "..MMMMMMMM..",
            "............",
        ],
    },
    GameMeta {
        slug: "bureau-of-ash",
        category: Category::Strategy,
        default_theme: "obsidian",
        title: "The Bureau of Ash",
        badge: "ДЕТЕКТИВ",
        short_hook: "Нуар-допрос: следи за пульсом ЭКГ и ломай алиби!",
        long_desc: &[
            "Нуарный детектив с крупным анимированным портретом подозреваемого и живым монитором пульса (ЭКГ).",
            "Выбирай тактику допроса и предъявляй нужные улики: когда подозреваемый врёт, его пульс резко скачет с 72 до 135 ударов!",
            "Поймай ложь на противоречии и раскрой серию запутанных дел Бюро Пепла."
        ],
        controls: &[("← / → / 1-3", "Выбор улики"), ("Space / Enter", "Предъявить"), ("↑ / ↓", "Давить / Мягко")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....GGGG....",
            "...GGGGGG...",
            "..GGGGGGGG..",
            "...DDWWDD...",
            "...DDDDDD...",
            "....DDDD....",
            "..EE.EE.EE..",
            ".E..E..E..E.",
        ],
    },
    GameMeta {
        slug: "autowar-cell",
        category: Category::Strategy,
        default_theme: "velvet",
        title: "AUTOWAR // CELL",
        badge: "АВТОБАТЛЕР",
        short_hook: "Бой клеточных роёв: Фаланга, Вирус и Митоз",
        long_desc: &[
            "Зрелищный автобатлер в чашке Петри: собирай и эволюционируй свою армию живых клеток.",
            "Комбинируй бронированную Фалангу, стремительный Вирус и делящийся Митоз, расставляй строй и наблюдай эпическое сражение роёв в реальном времени.",
            "После каждой победы выбирай новую мутацию и побеждай всё более сильные штаммы!"
        ],
        controls: &[("← / → / 1-3", "Выбор клетки"), ("Space / Enter", "В бой / Мутация"), ("R", "Новый штамм")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....EEEE....",
            "..EEEEEEEE..",
            ".EEEWWWWEEE.",
            ".EEWWEEWWEE.",
            ".EEEWWWWEEE.",
            "..EEEEEEEE..",
            "....EEEE....",
            "............",
        ],
    },
    GameMeta {
        slug: "ashen-colony",
        category: Category::Strategy,
        default_theme: "arctic",
        title: "ASHEN COLONY",
        badge: "БУНКЕР",
        short_hook: "Выживание в -60°C: угольный генератор и жители",
        long_desc: &[
            "Стратегия выживания подземного бункера в духе Frostpunk во время ледяной бури.",
            "Управляй мощностью центрального угольного генератора, распределяй добычу угля и еды, и принимай указы ради спасения колонии.",
            "Следи за теплокартой отсеков и продержись все 12 дней Великой Стужи!"
        ],
        controls: &[("↑ / ↓", "Мощность печи"), ("1-3 / ←→", "Указ / Ресурсы"), ("Space", "Следующий день")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....OOOO....",
            "...OOGGOO...",
            "..OOGWWGOO..",
            ".DDGGGGGGDD.",
            ".DDDDDDDDDD.",
            ".DDCCDDCCDD.",
            ".DDDDDDDDDD.",
            "............",
        ],
    },

    // =================== КАРТЫ & РОГАЛИК-КАЗИНО (8) ===================
    GameMeta {
        slug: "blackjack",
        category: Category::Cards,
        default_theme: "velvet",
        title: "Blackjack 21",
        badge: "КАРТЫ",
        short_hook: "Спокойный классический Блэкджек с крупными картами",
        long_desc: &[
            "Эталонный, спокойный и кристально понятный Блэкджек 21 на бархатном зелёном сукне.",
            "Крупные читаемые карты во весь экран и большие наглядные кнопки действий прямо под твоей рукой: «Взять карту», «Хватит», «Удвоить» и «Разделить».",
            "Набери сумму ближе к 21, чем у дилера (не перебрав!). Натуральный Блэкджек платит 3 к 2."
        ],
        controls: &[("Space / ↑", "Взять карту / Раздать"), ("↓", "Хватит"), ("→", "Удвоить ×2"), ("1-4", "Ставка")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".WWWWWW.....",
            ".WKKWWWWWWW.",
            ".WKKWWWRRWW.",
            ".WWWWWWRRWW.",
            ".WWKKWWWWWW.",
            ".WWWWWWWRRW.",
            ".WWWWWWWWWW.",
            "............",
        ],
    },
    GameMeta {
        slug: "texas-holdem",
        category: Category::Cards,
        default_theme: "velvet",
        title: "Texas Hold'em",
        badge: "ПОКЕР",
        short_hook: "Техасский Холдем за финальным столом против ИИ",
        long_desc: &[
            "Полноценный безлимитный Техасский Холдем (Префлоп, Флоп, Тёрн, Ривер) с крупными картами стола.",
            "Сразу видно название твоей текущей комбинации (Пара, Стрит, Флеш, Фулл-Хаус) и понятные кнопки: Чек/Колл, Рейз или Фолд.",
            "Обыграй адаптивного оппонента-акулу и забери весь банк стола!"
        ],
        controls: &[("Space", "Чек / Колл"), ("↑ / →", "Повысить (Рейз)"), ("↓", "Сбросить (Фолд)"), ("1-3", "Размер")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "............",
            "..RR....RR..",
            ".RRRR..RRRR.",
            ".RRRRRRRRRR.",
            "..RRRRRRRR..",
            "...RRRRRR...",
            "....RRRR....",
            ".....RR.....",
        ],
    },
    GameMeta {
        slug: "baccarat",
        category: Category::Cards,
        default_theme: "velvet",
        title: "Baccarat VIP",
        badge: "КАРТЫ",
        short_hook: "Баккара Пунто Банко: Игрок, Банкир или Ничья",
        long_desc: &[
            "Элегантная ВИП-баккара с настоящими правилами третьей карты и анимированным открытием карт.",
            "Поставь на Игрока (1:1), Банкира (0.95:1) или Ничью (8:1) и следи за серией на чистом табло истории.",
            "Выигрывает сторона, чья сумма карт (по последней цифре) ближе всего к 9!"
        ],
        controls: &[("← / → / 1-3", "Игрок / Банкир / Ничья"), ("↑ / ↓", "Ставка"), ("Space", "Раздать")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".....GG.....",
            "....GGGG....",
            "...GGGGGG...",
            "..GGGWWGGG..",
            "...GGGGGG...",
            "....GGGG....",
            ".....GG.....",
            "............",
        ],
    },
    GameMeta {
        slug: "video-poker",
        category: Category::Cards,
        default_theme: "obsidian",
        title: "Video Poker 9/6",
        badge: "ПОКЕР",
        short_hook: "5 огромных карт, HOLD-метки и таблица выплат",
        long_desc: &[
            "Классический автомат Jacks or Better (9/6) с 5 гигантскими картами во всю ширину экрана.",
            "Выбирай карты, которые хочешь ОСТАВИТЬ (кнопки [1-5] или стрелки + [↑]), а остальные заменятся новой раздачей.",
            "Любая пара от Валетов и выше приносит выигрыш, а Роял-Флеш платит джекпот ×250!"
        ],
        controls: &[("← / →", "Выбор карты"), ("↑ / 1-5", "Оставить (HOLD)"), ("Space", "Раздать / Заменить")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....CCCC....",
            "...CCCCCC...",
            "..CC....CC..",
            ".CCCCCCCCCC.",
            "..CCCCCCCC..",
            "....CCCC....",
            "...CCCCCC...",
            "............",
        ],
    },
    GameMeta {
        slug: "three-card-poker",
        category: Category::Cards,
        default_theme: "noir",
        title: "Three Card Poker",
        badge: "ПОКЕР",
        short_hook: "Быстрый 3-карточный покер против дилера + Pair+",
        long_desc: &[
            "Сверхбыстрый и азартный покер на 3 картах: решение принимается за один ход — Играть или Пасовать.",
            "Стрит здесь старше Флеша, а дополнительный бонус Pair Plus платит до 40 к 1 за Стрит-Флеш!",
            "Дилер открывается от Дамы-старшей — если у него слабее, ты сразу забираешь Анте."
        ],
        controls: &[("Space / ↑", "Играть (Play)"), ("↓", "Пас (Fold)"), ("← / →", "Ставка")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".WWW.WWW.WWW",
            ".WRW.WKW.WRW",
            ".WWW.WWW.WWW",
            ".WWW.WWW.WWW",
            "............",
            "..GGGGGGGG..",
            "............",
            "............",
        ],
    },
    GameMeta {
        slug: "seka-ochko",
        category: Category::Cards,
        default_theme: "warm",
        title: "Очко 21 / Сека",
        badge: "36 КАРТ",
        short_hook: "Классическое Очко на 36 карт + Золотое Очко (A+A)",
        long_desc: &[
            "Знакомое каждому «Очко» на колоде из 36 карт с правилом Золотого Очка (два туза = мгновенная победа!).",
            "Валет = 2, Дама = 3, Король = 4, Туз = 11. Удобные крупные кнопки на русском: «Ещё карту» или «Хватит».",
            "Атмосферный тёплый стол и моментальные раунды."
        ],
        controls: &[("Space / ↑", "Ещё карту / Раздать"), ("↓", "Хватит"), ("← / →", "Ставка")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....GGGG....",
            "..GGWWWWGG..",
            ".GGWWRRWWGG.",
            ".GGWRRRRWG..",
            ".GGWWRRWWGG.",
            "..GGWWWWGG..",
            "....GGGG....",
            "............",
        ],
    },
    GameMeta {
        slug: "symbolic-debt",
        category: Category::Cards,
        default_theme: "obsidian",
        title: "Symbolic Debt",
        badge: "РОГАЛИК-СЛОТ",
        short_hook: "Слот-декбилдер 5×4: синергии Ключ+Сундук, Кот+Молоко",
        long_desc: &[
            "Увлекательный рогалик-слот в духе Luck Be a Landlord: крути барабан 5×4 с крупными пиксельными иконками и плати аренду каждые 5 спинов!",
            "После каждого спина добавляй 1 из 3 новых символов в свою колоду. Собирай мощные синергии: Кот пьёт Молоко (×5), Ключ открывает Сундук (+80), Пчела опыляет Цветок!",
            "Собери экономический движок, который приносит тысячи монет за один оборот."
        ],
        controls: &[("Space / Enter", "Крутить / Выбрать"), ("← / → / 1-3", "Выбор символа")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".GGGGGGGGGG.",
            ".GDDGDDGDDG.",
            ".GWGGRGGCG.",
            ".GDDGDDGDDG.",
            ".GGGGGGGGGG.",
            "...GDDDDG...",
            "..GGGGGGGG..",
            "............",
        ],
    },
    GameMeta {
        slug: "devils-ante",
        category: Category::Cards,
        default_theme: "noir",
        title: "Devil's Ante",
        badge: "BALATRO",
        short_hook: "Рогалик-покер: Фишки × Множитель и комбо Джокеров",
        long_desc: &[
            "Затягивающий покер-рогалик в стиле Balatro: собирай покерные комбинации, чтобы пробить целевой счёт Блайнда.",
            "Отмечай до 5 карт в руке ([↑] — поднять карту) — игра сразу показывает точную формулу Фишки × Множитель! После победы выбирай мощных Джокеров (+Фишки, +Мульт, ×Мульт).",
            "Комбинируй Джокеров, переигрывай Босс-блайнды и разгоняй счёт до десятков тысяч!"
        ],
        controls: &[("← / →", "Курсор"), ("↑ / 1-7", "Выбрать карту"), ("Space", "Сыграть"), ("↓ / X", "Сбросить")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "..RR....RR..",
            ".RRRR..RRRR.",
            "..GGGGGGGG..",
            "..GGWGGWGG..",
            "..GGGGGGGG..",
            "...GGRRGG...",
            "....GGGG....",
            "............",
        ],
    },

    // =================== СТОЛЫ & КОСТИ (6) ===================
    GameMeta {
        slug: "roulette",
        category: Category::Tables,
        default_theme: "velvet",
        title: "European Roulette",
        badge: "РУЛЕТКА",
        short_hook: "Большое крутящееся EU-колесо и понятное поле ставок",
        long_desc: &[
            "Настоящая Европейская рулетка с одним зелёным Зеро и огромным плавно крутящимся колесом во всю высоту экрана.",
            "Выбирай любую простую ставку прямо кнопками: Красное, Чёрное, Чёт/Нечёт, Дюжина или конкретное число (35:1) — и запускай шарик!",
            "Правило La Partage возвращает половину ставки на равные шансы при выпадении 0."
        ],
        controls: &[("←→↑↓", "Выбор ставки"), ("Enter", "Поставить фишку"), ("Space", "Крутить"), ("X", "Очистить")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "...RRRRRR...",
            "..RGGKKGGR..",
            ".RGKGGGGKGR.",
            ".RKGWWWWGKR.",
            ".RGKGGGGKGR.",
            "..RGGKKGGR..",
            "...RRRRRR...",
            "............",
        ],
    },
    GameMeta {
        slug: "craps",
        category: Category::Tables,
        default_theme: "velvet",
        title: "Vegas Craps",
        badge: "КОСТИ",
        short_hook: "Две огромные 3D-кости: Pass Line, Point и Free Odds",
        long_desc: &[
            "Классический стол крэпса в Лас-Вегасе с двумя крупными анимированными игральными костями.",
            "Первый бросок (Come-Out): 7 или 11 — мгновенная победа! 2, 3 или 12 — проигрыш. Любое другое число становится твоим «Поинтом» — выбей его раньше, чем выпадет 7!",
            "Игра наглядно подсвечивает текущий этап и нужные числа прямо на столе."
        ],
        controls: &[("Space / Enter", "Бросить кости"), ("← / →", "Размер ставки"), ("↑ / ↓", "Тип ставки")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".WWWWW......",
            ".WRWKW......",
            ".WWWWW.WWWWW",
            ".WKWKW.WKWKW",
            ".WWWWW.WWKWW",
            ".......WKWKW",
            ".......WWWWW",
            "............",
        ],
    },
    GameMeta {
        slug: "sic-bo",
        category: Category::Tables,
        default_theme: "warm",
        title: "Golden Sic Bo",
        badge: "3 КОСТИ",
        short_hook: "3 кости под куполом: Малое/Большое и Тройка 30:1",
        long_desc: &[
            "Древняя азиатская игра на 3 крупных анимированных костях с мгновенными ставками и ясными коэффициентами.",
            "Ставь на Малое (4–10), Большое (11–17), Чёт/Нечёт или охоться за Любой Тройкой (30 к 1)!",
            "Всё поле ставок — крупные понятные ячейки с подсветкой выигрышных зон."
        ],
        controls: &[("← / →", "Выбор ставки"), ("↑ / ↓", "Размер фишки"), ("Space", "Бросить 3 кости")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....GGGG....",
            "...GWWWWG...",
            "..GWWKKWWG..",
            ".GWWWWWWWWG.",
            ".GWKWGGWKW.",
            ".GGGGGGGGGG.",
            "............",
            "............",
        ],
    },
    GameMeta {
        slug: "crazy-tty",
        category: Category::Tables,
        default_theme: "noir",
        title: "Crazy Wheel Show",
        badge: "ШОУ",
        short_hook: "Огромное колесо 54 сектора + Top Slot множитель до ×25",
        long_desc: &[
            "Яркое ТВ-шоу с гигантским разноцветным колесом фортуны и верхним барабаном множителей Top Slot!",
            "Выбери сектор (×1, ×2, ×5, ×10 или БОНУС-раунд), крути колесо — если Top Slot совпадёт с твоим сектором, выплата умножается до ×25!",
            "Выпадение бонуса запускает отдельный раунд с гарантированным крупным призом."
        ],
        controls: &[("← / → / 1-5", "Выбор сектора"), ("↑ / ↓", "Ставка"), ("Space", "Крутить колесо")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "...GGCCGG...",
            "..RRMMMMRR..",
            ".EEGGGGGGEE.",
            ".CCGGWWGGCC.",
            ".EEGGGGGGEE.",
            "..RRMMMMRR..",
            "...GGCCGG...",
            "............",
        ],
    },
    GameMeta {
        slug: "liars-dice",
        category: Category::Tables,
        default_theme: "warm",
        title: "Liar's Dice",
        badge: "БЛЕФ",
        short_hook: "Пиратский блеф на костях против 2 умных соперников",
        long_desc: &[
            "Легендарная настольная игра в блеф (Перудо): ты видишь свои 5 костей и делаешь ставку, сколько костей нужного номинала лежит на ВСЁМ столе.",
            "Повышай ставку ([←→↑↓] + [Enter]) или кричи «НЕ ВЕРЮ!» ([X]), если думаешь, что соперник блефует.",
            "Проигравший вскрытие теряет одну кость — останься последним за столом!"
        ],
        controls: &[("← / →", "Номинал (1-6)"), ("↑ / ↓", "Количество"), ("Space", "Сделать ставку"), ("X", "НЕ ВЕРЮ!")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "...OOOOOO...",
            "..OOOOOOOO..",
            "..OODDDDOO..",
            "...OOOOOO...",
            "............",
            "..WWWW.WWWW.",
            "..WKKW.WKKW.",
            "..WWWW.WWWW.",
        ],
    },
    GameMeta {
        slug: "farkle-zonk",
        category: Category::Tables,
        default_theme: "warm",
        title: "Farkle // Zonk",
        badge: "6 КОСТЕЙ",
        short_hook: "Жадность или расчёт: 6 костей, комбо и риск Zonk!",
        long_desc: &[
            "Азартная тавернная игра на 6 крупных костях до 5 000 очков.",
            "Бросай кости: единицы (100), пятёрки (50), тройки и стрит приносят очки. Откладывай нужные кости и решай: забрать очки в банк [↓] или рискнуть и кинуть оставшиеся!",
            "Если ни одна кость не сыграла — ZONK, очки раунда сгорают. Использовал все 6 — Hot Dice, бросай заново!"
        ],
        controls: &[("← / → / 1-6", "Отложить кость"), ("Space", "Бросить"), ("↓ / X", "Забрать в банк")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".WWWW..WWWW.",
            ".WRKW..WKKW.",
            ".WWWW..WWWW.",
            "............",
            ".GGGG..WWWW.",
            ".GKKG..WKKW.",
            ".GGGG..WWWW.",
            "............",
        ],
    },

    // =================== КРИПТО & ТОТАЛИЗАТОР (10) ===================
    GameMeta {
        slug: "crash-ascent",
        category: Category::Crypto,
        default_theme: "slate",
        title: "Crash // Ascent",
        badge: "КРАШ",
        short_hook: "Большая ракета, плавная кривая и гигантский множитель",
        long_desc: &[
            "Адреналиновый полёт ракеты с растущим в реальном времени множителем от 1.00× до небес!",
            "Следи за крупным графиком взлёта и успей нажать [Space] (ЗАБРАТЬ) за долю секунды до взрыва ракеты.",
            "Честная генерация раунда на базе SHA-256 и понятная история последних полётов."
        ],
        controls: &[("Space / Enter", "Старт / ЗАБРАТЬ!"), ("← / →", "Размер ставки")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "........WW..",
            ".......WWWW.",
            "......WWCCW.",
            ".....WWWW...",
            "....OO......",
            "..EE........",
            ".EE.........",
            "EE..........",
        ],
    },
    GameMeta {
        slug: "mines-depth",
        category: Category::Crypto,
        default_theme: "arctic",
        title: "Mines // Depth",
        badge: "САПЁР",
        short_hook: "Поле 5×5: находи кристаллы, обходи мины, забирай куш",
        long_desc: &[
            "Крупное поле 5×5 из 25 бронированных ячеек: под ними спрятаны сияющие изумрудные кристаллы и скрытые мины.",
            "Каждый открытый кристалл мгновенно увеличивает твой множитель. В любой момент жми [X] чтобы безопасно забрать выигрыш!",
            "Настраивай число мин (от 3 до 12) ради баланса между спокойной игрой и огромными иксами."
        ],
        controls: &[("←→↑↓", "Выбор ячейки"), ("Space / Enter", "Открыть"), ("X / C", "Забрать"), ("1-4", "Мины")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....EEEE....",
            "...EEEEEE...",
            "..EEWWWWEE..",
            "..EEEEEEEE..",
            "...EEEEEE...",
            "....EEEE....",
            ".....EE.....",
            "............",
        ],
    },
    GameMeta {
        slug: "tty-buckshot",
        category: Category::Crypto,
        default_theme: "noir",
        title: "TTY Buckshot",
        badge: "ДУЭЛЬ",
        short_hook: "Напряжённая дуэль с Дилером: дробовик, лупа и пила",
        long_desc: &[
            "Атмосферная настольная дуэль против мрачного Дилера в стиле Buckshot Roulette.",
            "Перед каждым раундом показывают сколько в патроннике боевых (красных) и холостых (синих) патронов. Стреляй в Дилера или в себя (холостой даёт дополнительный ход!).",
            "Используй предметы: Лупа (посмотреть патрон), Пила (урон ×2), Напиток (сбросить патрон), Сигарета (+1 жизнь)."
        ],
        controls: &[("Space / ↑", "Стрелять в Дилера"), ("↓", "В себя"), ("1-4", "Предмет")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "............",
            "............",
            "..DDDDDDDD..",
            ".DDDDDDDDDD.",
            ".OODDD......",
            "OO..........",
            "............",
            "............",
        ],
    },
    GameMeta {
        slug: "degen-tick",
        category: Category::Crypto,
        default_theme: "obsidian",
        title: "Degen Tick ×100",
        badge: "ТРЕЙДИНГ",
        short_hook: "Живые японские свечи, LONG/SHORT с плечом и PnL",
        long_desc: &[
            "Симулятор фьючерсного терминала с чётким графиком японских свечей во весь экран.",
            "Открывай LONG [↑] или SHORT [↓], следи за красной линией ликвидации и закрывай позицию в плюс нажатием [Space]!",
            "Понятный крупный индикатор прибыли PnL и выбор кредитного плеча от ×10 до ×100."
        ],
        controls: &[("↑", "Открыть LONG"), ("↓", "Открыть SHORT"), ("Space", "Закрыть позицию"), ("← / →", "Плечо")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".........E..",
            "....E...EEE.",
            "...EEE..EEE.",
            "..REEE..EEE.",
            "..RRR....E..",
            "..RRR.......",
            "...R........",
            "............",
        ],
    },
    GameMeta {
        slug: "plinko",
        category: Category::Crypto,
        default_theme: "slate",
        title: "Plinko Pyramid",
        badge: "ФИЗИКА",
        short_hook: "Большая пирамида пинов, мульти-шары и корзины ×16",
        long_desc: &[
            "Медитативная физическая пирамида Плинко: запускай шарики одним нажатием [Space] и смотри, как они отскакивают от светящихся пинов!",
            "Можно бросать сразу серию шаров подряд — крайние корзины приносят до ×16 к ставке.",
            "Переключай уровень риска (Низкий / Средний / Высокий) в любой момент."
        ],
        controls: &[("Space / Enter", "Бросить шар"), ("← / →", "Ставка"), ("↑ / ↓", "Риск")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".....GG.....",
            ".....WW.....",
            "....W..W....",
            "...W.GG.W...",
            "..W..W..W...",
            ".W.W.W.W.W..",
            "R.O.E.E.O.R.",
            "............",
        ],
    },
    GameMeta {
        slug: "dice-limbo",
        category: Category::Crypto,
        default_theme: "arctic",
        title: "Dice // Limbo",
        badge: "ШАНСЫ",
        short_hook: "Слайдер шанса 1–95%, мгновенный бросок и график банка",
        long_desc: &[
            "Стильный и кристально понятный крипто-дайс: двигай ползунок целевого числа и сразу видишь точный шанс победы и множитель.",
            "Жми [Space] для броска или [X] чтобы прогнать мгновенную серию из 50 ставок и увидеть кривую капитала в реальном времени!",
            "Честная математика с 99% возврата (RTP)."
        ],
        controls: &[("← / →", "Цель (Шанс)"), ("↑ / ↓", "Ставка"), ("Space", "Бросок"), ("X", "Авто ×25")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "............",
            ".EEEEEEEE...",
            ".EEEEEEEEGG.",
            ".EEEEEEEEGG.",
            ".EEEEEEEE...",
            "............",
            "..C..CC..C..",
            "............",
        ],
    },
    GameMeta {
        slug: "tower-keno",
        category: Category::Crypto,
        default_theme: "obsidian",
        title: "Tower Climb",
        badge: "БАШНЯ",
        short_hook: "Башня из 8 этажей: 3 двери, сокровища и рост (1.48)^k",
        long_desc: &[
            "Поднимайся на вершину 8-этажной башни сокровищ! На каждом этаже 3 крупные двери: за двумя спрятано золото, за одной — ловушка.",
            "Каждый пройденный этаж увеличивает твой выигрыш почти в полтора раза — на 8-м этаже ждёт куш ×22!",
            "В любой момент можно остановиться и забрать выигрыш клавишей [X]."
        ],
        controls: &[("← / → / 1-3", "Выбор двери"), ("Space / Enter", "Открыть"), ("X / C", "Забрать приз")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "....GGGG....",
            "...GDDDDG...",
            "..GDDGGDDG..",
            "..GDDDDDDG..",
            ".GDDGDDGDDG.",
            ".GDDDDDDDDG.",
            ".GGGGGGGGGG.",
            "............",
        ],
    },
    GameMeta {
        slug: "turbo-roach",
        category: Category::Crypto,
        default_theme: "warm",
        title: "Turbo Roach Bets",
        badge: "ГОНКИ",
        short_hook: "Забег 5 кибер-тараканов по дорожкам с лужами и турбо",
        long_desc: &[
            "Весёлый и азартный тотализатор: 5 крупных анимированных кибер-тараканов несутся по 5 широким дорожкам стадиона!",
            "У каждого бегуна свои характеристики: скорость, прохождение луж и финишный турбо-рывок. Выбирай фаворита или тёмную лошадку и жми [Space]!",
            "Во время забега можно ускорить камеру в 2× или 4× и поймать фотофиниш."
        ],
        controls: &[("1-5 / ↑↓", "Выбор бегуна"), ("← / →", "Ставка"), ("Space", "Старт / Ускорить")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "............",
            "...OOOOOO...",
            "..OOGGGGOO..",
            ".OOOOGGOOOW.",
            "..OOGGGGOO..",
            "...OO..OO...",
            "............",
            "............",
        ],
    },
    GameMeta {
        slug: "tty-arena",
        category: Category::Crypto,
        default_theme: "noir",
        title: "Gladiator Arena",
        badge: "АРЕНА",
        short_hook: "Бой гигантских пиксель-гладиаторов в Колизее",
        long_desc: &[
            "Зрелищная арена поединков: выбери своего чемпиона (Рыцарь, Берсерк, Киборг или Тень), сделай ставку и болей за него в живом бою!",
            "Огромные анимированные модели гладиаторов обмениваются ударами, критами, блоками и спецатаками с искрами и шкалами здоровья.",
            "Коэффициенты рассчитываются честно по характеристикам обоих бойцов."
        ],
        controls: &[("← / → / 1-2", "Выбор бойца"), ("↑ / ↓", "Ставка"), ("Space", "Начать бой!")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            "..WW....WW..",
            "...WW..WW...",
            "....WWWW....",
            ".....GG.....",
            "....GGGG....",
            "...WW..WW...",
            "..WW....WW..",
            "............",
        ],
    },
    GameMeta {
        slug: "scratch-tty",
        category: Category::Crypto,
        default_theme: "obsidian",
        title: "Scratch Ticket",
        badge: "СКРЕТЧ",
        short_hook: "Лотерейный билет 3×3: стирай фольгу, ищи 3 символа!",
        long_desc: &[
            "Крупный серебристый скретч-билет 3×3 прямо по центру экрана — стирай защитный слой монеткой ячейку за ячейкой!",
            "Собери 3 одинаковых призовых символа (Алмаз, Корона, Семёрка, Золото) и забери моментальный джекпот до ×50.",
            "Можно стирать по одной клетке [Space] или открыть весь билет сразу клавишей [X]."
        ],
        controls: &[("←→↑↓", "Выбор ячейки"), ("Space", "Стереть / Новый билет"), ("X", "Открыть всё")],
        icon_palette: PAL_CYAN,
        icon_pixels: &[
            ".GGGGGGGGGG.",
            ".GWWWWWWWWG.",
            ".GWGGWWGGWG.",
            ".GWWWWWWWWG.",
            ".GWGGWWGGWG.",
            ".GWWWWWWWWG.",
            ".GGGGGGGGGG.",
            "............",
        ],
    },
];

pub fn find_meta(slug: &str) -> &'static GameMeta {
    GAMES.iter().find(|g| g.slug == slug).unwrap_or(&GAMES[0])
}

/// Renders a live, smooth, eye-friendly animated hero key-art scene inside the Game Browser's
/// right-hand showcase pane (`x0..x0+pw`, `y0..y0+ph` in pixel coordinates).
pub fn render_hero_preview(
    canvas: &mut PixelCanvas,
    slug: &str,
    x0: i32,
    y0: i32,
    pw: i32,
    ph: i32,
    t: f32,
    th: &Theme,
) {
    if pw < 12 || ph < 8 {
        return;
    }
    let meta = find_meta(slug);
    let top_bg = lerp_rgb(th.bg, th.bg2, 0.45);
    let bot_bg = lerp_rgb(th.bg2, th.panel, 0.55);
    canvas.fill_rect_grad_v(x0, y0, pw, ph, top_bg, bot_bg);
    canvas.stroke_rect_px(x0, y0, pw, ph, th.border);

    let cx = x0 + pw / 2;
    let cy = y0 + ph / 2;

    match meta.category {
        Category::Cards => {
            if slug == "symbolic-debt" {
                let hcx = cx * 2 + 1;
                let r = (ph as f32 * 0.28).clamp(4.0, 9.0);
                draw_hd_icon(canvas, hcx - (r * 3.4) as i32, cy, r, "cat", t);
                draw_hd_icon(canvas, hcx, cy, r, "diamond", t);
                draw_hd_icon(canvas, hcx + (r * 3.4) as i32, cy, r, "bee", t);
                return;
            }
            if slug == "devils-ante" {
                let hcx = cx * 2 + 1;
                let r = (ph as f32 * 0.34).clamp(5.0, 11.0);
                draw_hd_icon(canvas, hcx, cy, r, "joker", t);
                return;
            }
            // Animated fanned warm-ivory playing cards!
            let cell_x0 = (x0 + 3).max(0) as usize;
            let cell_y0 = (y0 / 2 + 1).max(0) as usize;
            let cw = ((pw as usize).saturating_sub(14) / 3).clamp(7, 11);
            let ch = ((ph as usize / 2).saturating_sub(2)).clamp(5, 8);
            let bob = ((t * 2.5).sin() * 1.0).round() as isize;
            let cards = [
                Card { rank: 14, suit: Suit::Spades },
                Card { rank: 13, suit: Suit::Hearts },
                Card { rank: 12, suit: Suit::Diamonds },
            ];
            let step = (cw + 2).min(((pw as usize).saturating_sub(cw + 6)) / 2);
            let tot = step * 2 + cw;
            let sx = cell_x0 + ((pw as usize).saturating_sub(6 + tot)) / 2;
            for (i, &c) in cards.iter().enumerate() {
                let r = (cell_y0 as isize + if i == 1 { bob } else { 0 }).max(0) as usize;
                draw_card(canvas, sx + i * step, r, cw, ch, c, false, if i == 1 { Some(th.gold) } else { None });
            }
        }
        Category::Tables => {
            if slug == "roulette" || slug == "crazy-tty" {
                let cols = if slug == "roulette" {
                    vec![
                        rgb(52, 162, 98), rgb(188, 54, 66), rgb(34, 38, 50), rgb(188, 54, 66),
                        rgb(34, 38, 50), rgb(188, 54, 66), rgb(34, 38, 50), rgb(188, 54, 66),
                        rgb(34, 38, 50), rgb(188, 54, 66), rgb(34, 38, 50), rgb(188, 54, 66),
                    ]
                } else {
                    vec![
                        rgb(104, 206, 238), rgb(236, 186, 86), rgb(216, 108, 138), rgb(104, 212, 152),
                        rgb(186, 146, 236), rgb(236, 156, 84), rgb(104, 206, 238), rgb(236, 186, 86),
                    ]
                };
                let rad = (ph / 2 - 4).clamp(8, 18);
                draw_wheel_px(canvas, cx, cy + 1, rad, &cols, t * 0.9, Some((-t * 2.1, 0.78)), "17", rgb(188, 54, 66));
            } else {
                let sz = (ph / 2).clamp(9, 14);
                let v1 = ((t * 1.4) as u8 % 6) + 1;
                let v2 = (((t * 1.4) as u8 + 3) % 6) + 1;
                let bob = (t * 3.0).sin() * 2.0;
                draw_die_px(canvas, cx - sz, cy + bob as i32, sz, v1, false, false);
                draw_die_px(canvas, cx + sz, cy - bob as i32, sz, v2, true, false);
            }
        }
        Category::Crypto => {
            let hcx = cx * 2 + 1;
            let hcy = cy;
            match slug {
                "crash-ascent" => {
                    let n = (pw * 2 - 16).max(10);
                    let mut px0 = (x0 * 2 + 8) as f32;
                    let mut py0 = (y0 + ph - 4) as f32;
                    let phase = (t * 0.45).fract().max(0.15);
                    for i in 1..=n {
                        let frac = i as f32 / n as f32;
                        if frac > phase { break; }
                        let nx = (x0 * 2 + 8 + i) as f32;
                        let ny = (y0 + ph - 4) as f32 - (frac * frac) * (ph - 8) as f32;
                        canvas.aa_line_hd(px0, py0, nx, ny, th.good, 0.95);
                        px0 = nx;
                        py0 = ny;
                    }
                    draw_hd_rocket(canvas, px0, py0, (ph as f32 * 0.34).clamp(6.0, 12.0), -0.65, 1.0, t);
                }
                "turbo-roach" => {
                    let hx = (x0 * 2 + 14) as f32 + ((t * 28.0).rem_euclid((pw * 2 - 28).max(10) as f32));
                    draw_hd_cyber_roach(canvas, hx, hcy as f32, (ph as f32 * 0.32).clamp(6.0, 11.0), t * 14.0, true, rgb(236, 126, 72), rgb(252, 206, 114));
                }
                "mines-depth" => {
                    let r = (ph as f32 * 0.30).clamp(5.0, 10.0);
                    draw_hd_icon(canvas, hcx - (r * 3.0) as i32, hcy, r, "emerald", t);
                    draw_hd_icon(canvas, hcx + (r * 3.0) as i32, hcy, r, "bomb", t);
                }
                "tty-arena" => {
                    let sz = (ph as f32 * 0.62).clamp(10.0, 18.0);
                    let fy = (y0 + ph - 3) as f32;
                    draw_hd_gladiator(canvas, hcx as f32 - sz * 2.2, fy, sz, 0, t * 5.0, true, (t * 2.0).sin() > 0.2, rgb(104, 214, 242), rgb(246, 204, 96), None);
                    draw_hd_gladiator(canvas, hcx as f32 + sz * 2.2, fy, sz, 3, t * 5.0 + 1.4, false, (t * 2.0).sin() < -0.2, rgb(232, 92, 112), rgb(252, 206, 98), None);
                }
                "tty-buckshot" => {
                    let ds = (ph as f32 * 0.62).clamp(12.0, 22.0);
                    draw_hd_noir_dealer(canvas, hcx as f32, y0 as f32 + ph as f32 * 0.36, ds, t, None);
                    draw_hd_shotgun(canvas, hcx as f32, y0 as f32 + ph as f32 * 0.78, (ph as f32 * 0.28).clamp(6.0, 11.0), false, None);
                }
                "tower-keno" | "scratch-tty" => {
                    let r = (ph as f32 * 0.32).clamp(5.0, 10.0);
                    draw_hd_icon(canvas, hcx - (r * 2.6) as i32, hcy, r, "chest", t);
                    draw_hd_icon(canvas, hcx + (r * 2.6) as i32, hcy, r, "diamond", t);
                }
                "degen-tick" => {
                    let n = (pw * 2 - 16).max(10);
                    let mut px0 = (x0 * 2 + 8) as f32;
                    let mut py0 = cy as f32;
                    for i in 1..=(n / 6).max(4) {
                        let nx = (x0 * 2 + 8 + i * 6) as f32;
                        let ny = cy as f32 - ((i as f32 * 0.8 + t * 2.5).sin() * (ph as f32 * 0.30));
                        let col = if ny < py0 { th.good } else { th.bad };
                        canvas.aa_line_hd(px0, py0, nx, ny, col, 0.95);
                        canvas.fill_rect_hd(nx as i32 - 1, ny.min(py0) as i32, 3, ((ny - py0).abs().max(2.0)) as i32, col);
                        px0 = nx;
                        py0 = ny;
                    }
                }
                _ => {
                    let bob = ((t * 2.6).sin() * 2.0).round() as i32;
                    let sc = ((ph as f32 / 11.0).min(pw as f32 / 16.0)).clamp(1.2, 2.2);
                    blit_sprite_centered(canvas, meta.icon_pixels, meta.icon_palette, cx, cy + bob, sc, sc, false, Some(OUTLINE_DARK), None);
                }
            }
        }
        _ => {
            // Arcade & Strategy: 32/64-bit HD animated hero showcase!
            let hcx = (cx * 2 + 1) as f32;
            let hcy = cy as f32;
            let horizon = y0 + ph - 5;
            canvas.fill_rect_px(x0 + 1, horizon, pw - 2, 4, scale_rgb(th.panel, 0.85));
            canvas.fill_rect_px(x0 + 1, horizon, pw - 2, 1, th.border);
            let fy = horizon as f32;
            let sz = (ph as f32 * 0.62).clamp(10.0, 20.0);
            match slug {
                "cyber-runner" => {
                    draw_hd_runner(canvas, hcx - sz * 1.6, fy, sz, RunnerPose::Run, t * 11.0, t, None);
                    draw_hd_drone(canvas, hcx + sz * 2.2, fy - sz * 0.55 + (t * 3.0).sin() * 2.0, sz * 0.48, t, rgb(236, 78, 98), None);
                }
                "katana-zero" => {
                    let slashing = (t * 2.2).sin() > 0.45;
                    draw_hd_samurai(canvas, hcx - sz * 1.5, fy, sz, if slashing { SamuraiPose::Slash } else { SamuraiPose::Run }, t * 9.0, true, t, None);
                    draw_hd_soldier(canvas, hcx + sz * 2.1, fy, sz * 0.95, 1, t * 5.0, true, None);
                }
                "space-blaster" => {
                    let ship_s = (ph as f32 * 0.36).clamp(7.0, 12.0);
                    draw_hd_space_enemy(canvas, hcx - ship_s * 2.2, y0 as f32 + ph as f32 * 0.30, ship_s * 0.9, 0, t, None);
                    draw_hd_space_enemy(canvas, hcx + ship_s * 2.2, y0 as f32 + ph as f32 * 0.30, ship_s * 1.0, 2, t, None);
                    draw_hd_starfighter(canvas, hcx, y0 as f32 + ph as f32 * 0.68 + (t * 3.0).sin() * 1.5, ship_s, rgb(228, 240, 252), rgb(54, 108, 174), rgb(104, 232, 252), 1.0, t, false, None);
                }
                "typerunner-kinetic" => {
                    draw_hd_starfighter(canvas, hcx, hcy + (t * 3.0).sin() * 2.0, (ph as f32 * 0.42).clamp(7.0, 14.0), rgb(228, 240, 252), rgb(54, 108, 174), rgb(104, 232, 252), 1.0, t, true, None);
                }
                "vampire-shell" => {
                    draw_hd_vampire_unit(canvas, hcx - sz * 1.6, fy, sz * 0.95, 0, t * 6.0, true, None);
                    draw_hd_vampire_unit(canvas, hcx, fy - sz * 0.45, sz * 0.58, 1, t * 8.0, false, None);
                    draw_hd_vampire_unit(canvas, hcx + sz * 1.8, fy, sz * 1.08, 3, t * 4.5, false, None);
                }
                "autowar-cell" => {
                    draw_hd_bio_cell(canvas, hcx - sz * 1.5, hcy, sz * 0.72, 0, t * 5.0, true, None);
                    draw_hd_bio_cell(canvas, hcx + sz * 1.5, hcy, sz * 0.72, 1, t * 6.0, false, None);
                }
                "cargo-and-rust" => {
                    draw_hd_freighter(canvas, hcx - sz * 1.1, y0 as f32 + ph as f32 * 0.38, (ph as f32 * 0.42).clamp(8.0, 14.0), false);
                    draw_hd_astronaut(canvas, hcx + sz * 1.8, fy, sz * 0.78, t * 5.0, false);
                }
                "bureau-of-ash" => {
                    draw_hd_noir_portrait(canvas, x0 * 2 + 4, y0 + 2, pw * 2 - 8, ph - 4, 0, 0.35, t);
                }
                "ashen-colony" => {
                    canvas.radial_glow_hd(hcx as i32, (fy - sz * 0.4) as i32, (pw * 2) / 3, ph / 2, rgb(246, 152, 62), 0.35);
                    draw_hd_worker(canvas, hcx - sz * 1.4, fy, sz * 0.78, t * 6.0, true, rgb(224, 142, 68));
                    draw_hd_worker(canvas, hcx + sz * 1.4, fy, sz * 0.78, t * 6.0 + 2.0, false, rgb(92, 168, 212));
                }
                "depth-000" => {
                    draw_hd_submarine(canvas, hcx - sz * 0.8, hcy + (t * 2.0).sin() * 2.0, (ph as f32 * 0.38).clamp(7.0, 14.0), true, t, (pw as f32) * 0.65);
                }
                "symbolic-debt" => {
                    let r = (ph as f32 * 0.28).clamp(4.0, 9.0);
                    draw_hd_icon(canvas, hcx as i32 - (r * 3.2) as i32, hcy as i32, r, "cat", t);
                    draw_hd_icon(canvas, hcx as i32, hcy as i32, r, "diamond", t);
                    draw_hd_icon(canvas, hcx as i32 + (r * 3.2) as i32, hcy as i32, r, "bee", t);
                }
                "devils-ante" => {
                    let r = (ph as f32 * 0.34).clamp(5.0, 11.0);
                    draw_hd_icon(canvas, hcx as i32, hcy as i32, r, "joker", t);
                }
                _ => {
                    let bob = ((t * 3.0).sin() * 2.0).round() as i32;
                    let sc = ((ph as f32 / 11.0).min(pw as f32 / 16.0)).clamp(1.2, 2.2);
                    blit_sprite_centered(canvas, meta.icon_pixels, meta.icon_palette, cx, cy - 1 + bob, sc, sc, false, Some(OUTLINE_DARK), None);
                }
            }
        }
    }
}
