//! Tells a click of the knob from the noise next to it.
//!
//! The knob on the Waveshare board has two lines, one per direction. A click pulls its line
//! low and lets it go again: for as little as 1 ms on a spin as fast as a hand manages, for a
//! few hundred on a slow click. That much is simple. What is not is measured in [`recorded`],
//! taken from the real board on 2026-09-16 and, the two spins, on 2026-12-26:
//!
//! - About 130 to 290 microseconds after a line **rises**, the *other* line throws a train of
//!   three to seventeen low spikes, each 1 to 44 microseconds wide. Every click in the
//!   recordings but one (the first of `SLOW_CLOCKWISE`), never after a fall. It is electrical, not contact bounce.
//! - The line that is clicking bounces a little at its own edges as well: spikes up to about
//!   60 microseconds. In the anticlockwise spin it also shows one to three spikes about half a
//!   millisecond after its rise.
//!
//! A driver that takes "the line is low at an edge" for a click counts those spikes, and the
//! ones on the other line count *against* the click: the knob showed 25, 26, 25, 26. Whether
//! it does depends on how many microseconds the interrupt takes to look, which is why it came
//! and went.
//!
//! **What separates a click from a spike is how long the line stays low**: 61 microseconds
//! at most for a spike and under 140 for a whole train of them in these recordings, 1025 at least for a click. So a line is followed from its fall to its rise, and the pulse counts if it lasted
//! [`MIN_PULSE_US`]. Replayed against the recording this gives the true count in every burst
//! at every interrupt latency tried from 0 to 300 microseconds, where the old rule was right
//! at some and wrong at others.
//!
//! The click is counted when its pulse **ends**. For a slow click that is when the knob drops
//! into its detent, which is when a click feels finished.

/// The shortest time a line stays low for a real click, in microseconds.
///
/// The shortest click recorded is 1025 microseconds (in a spin of some 250 clicks a second,
/// 2026-12-26); the worst single spike is 61, and a train of spikes on the quiet line is
/// over within 136 of its first fall in the recordings kept here. It was 1000 until that spin was measured, which left
/// the shortest click 25 microseconds of room.
///
/// The handler looks at the pin some time after each edge, and not the same time after
/// each. Served late for a fall and on time for the rise, a click looks shorter by the
/// difference; served on time inside a spike and late after the train, the train looks like
/// one pulse longer by the difference. 600 leaves both about the same room: a click is safe
/// while the handler's lateness varies by less than 425 microseconds, the quiet line while
/// it varies by less than about 460. (At 400 a recorded train counted as a click with
/// delays of 136, 104 and 293 microseconds; at a steady delay, anything from 150 up counts
/// the recordings true.)
pub const MIN_PULSE_US: u64 = 600;

/// One of the knob's two lines.
#[derive(Clone, Debug, Default)]
pub struct PulseLine {
    /// When the pulse in progress began, if the line is low.
    fell_at: Option<u64>,
    /// The pulse in progress has been disowned, see [`PulseLine::forget`].
    forgotten: bool,
    /// When a disowned pulse rose. A fall right after it is the same click bouncing.
    disowned_rise: Option<u64>,
    /// When the last pulse too short to count rose: the opening bounce of a click, or a spike.
    short_rise: Option<u64>,
}

impl PulseLine {
    pub const fn new() -> Self {
        Self {
            fell_at: None,
            forgotten: false,
            disowned_rise: None,
            short_rise: None,
        }
    }

    /// Disowns the pulse in progress, if there is one: its end will not be a click, however
    /// long it lasted and however the line bounces before it rises. A front-end says this
    /// when a countdown finishes, so that a click begun while it ran does not answer the
    /// alarm.
    pub fn forget(&mut self) {
        self.forgotten = self.fell_at.is_some();
    }

    /// As [`PulseLine::forget`], for a front-end that can see the line: `low` is its level
    /// now, and `unserved` says that an edge of it is waiting to be looked at. A line found
    /// low with no fall on record fell a moment ago; that pulse is disowned too.
    ///
    /// A line found high right after a pulse too short to count may be a click in the gap of
    /// its opening bounce (a fall, one to thirty-one microseconds high, then the click proper, in
    /// three of the recordings). The bounce is usually over before anyone has looked, so an
    /// edge still unserved on a line that is high counts as such a pulse. A fall that follows
    /// within [`MIN_PULSE_US`] is disowned as that click; `sample` keeps to that window.
    pub fn forget_at(&mut self, low: bool, unserved: bool, now_us: u64) {
        if low {
            self.fell_at.get_or_insert(now_us);
        } else if self.fell_at.is_none() {
            if unserved {
                self.short_rise = Some(now_us);
            }
            if let Some(rose) = self.short_rise.take() {
                self.disowned_rise = Some(rose);
            }
        }
        self.forget();
    }

    /// Feeds in the level found after an edge, and says whether a click just ended.
    ///
    /// `now_us` is any clock in microseconds that only moves forward. Several edges may have
    /// gone by since the last call; only the level that is there now matters.
    pub fn sample(&mut self, low: bool, now_us: u64) -> bool {
        if low {
            if self.fell_at.is_none() {
                // A fall this soon after a disowned pulse rose is that pulse bouncing at its
                // start (up to 61 microseconds in the recordings), not a new click: two
                // clicks are never this close.
                let bounce = self
                    .disowned_rise
                    .take()
                    .is_some_and(|rose| now_us.saturating_sub(rose) < MIN_PULSE_US);
                self.forgotten = bounce;
                self.fell_at = Some(now_us);
            }
            // Already low means bounce inside a pulse; the pulse began when it first fell.
            return false;
        }
        let forgotten = core::mem::take(&mut self.forgotten);
        if forgotten {
            self.disowned_rise = Some(now_us);
        }
        let Some(fell_at) = self.fell_at.take() else {
            // Looked because of an edge, and found the line high with no fall on record: a
            // pulse too short to be seen low has just gone by.
            self.short_rise = Some(now_us);
            return false;
        };
        let lasted = now_us.saturating_sub(fell_at) >= MIN_PULSE_US;
        self.short_rise = (!lasted).then_some(now_us);
        lasted && !forgotten
    }
}

/// The knob as recorded on the real board: `(microseconds, GPIO8, GPIO7)` at every change of
/// either line, 1 high and 0 low. GPIO8 is the clockwise line.
pub mod recorded {
    /// Two slow clicks clockwise.
    pub const SLOW_CLOCKWISE: &[(u64, u8, u8)] = &[
        (0, 0, 1),
        (1, 1, 1),
        (32, 0, 1),
        (60041, 1, 1),
        (387565, 0, 1),
        (730519, 1, 1),
        (730682, 1, 0),
        (730683, 1, 1),
        (730684, 1, 0),
        (730689, 1, 1),
        (730700, 1, 0),
        (730702, 1, 1),
    ];

    /// Two slow clicks anticlockwise.
    pub const SLOW_ANTICLOCKWISE: &[(u64, u8, u8)] = &[
        (0, 1, 0),
        (111422, 1, 1),
        (111423, 1, 0),
        (111427, 1, 1),
        (111606, 0, 1),
        (111607, 1, 1),
        (111617, 0, 1),
        (111620, 1, 1),
        (111621, 0, 1),
        (111628, 1, 1),
        (111635, 0, 1),
        (111636, 1, 1),
        (111673, 0, 1),
        (111674, 1, 1),
        (111675, 0, 1),
        (111676, 1, 1),
        (111678, 0, 1),
        (111679, 1, 1),
        (221992, 1, 0),
        (222053, 1, 1),
        (222055, 1, 0),
        (285010, 1, 1),
        (285011, 1, 0),
        (285015, 1, 1),
        (285201, 0, 1),
        (285202, 1, 1),
        (285208, 0, 1),
        (285215, 1, 1),
        (285216, 0, 1),
        (285217, 1, 1),
        (285223, 0, 1),
        (285224, 1, 1),
        (285263, 0, 1),
        (285264, 1, 1),
        (285265, 0, 1),
        (285266, 1, 1),
    ];

    /// Four clicks of a quick spin anticlockwise.
    pub const FAST_ANTICLOCKWISE: &[(u64, u8, u8)] = &[
        (0, 1, 0),
        (17114, 1, 1),
        (17115, 1, 0),
        (17119, 1, 1),
        (17294, 0, 1),
        (17295, 1, 1),
        (17297, 0, 1),
        (17300, 1, 1),
        (17301, 0, 1),
        (17303, 1, 1),
        (17307, 0, 1),
        (17308, 1, 1),
        (17310, 0, 1),
        (17317, 1, 1),
        (17318, 0, 1),
        (17319, 1, 1),
        (17321, 0, 1),
        (17324, 1, 1),
        (17355, 0, 1),
        (17356, 1, 1),
        (17358, 0, 1),
        (17359, 1, 1),
        (17360, 0, 1),
        (17362, 1, 1),
        (17363, 0, 1),
        (17364, 1, 1),
        (17366, 0, 1),
        (17368, 1, 1),
        (17369, 0, 1),
        (17373, 1, 1),
        (17376, 0, 1),
        (17377, 1, 1),
        (17380, 0, 1),
        (17381, 1, 1),
        (43478, 1, 0),
        (58563, 1, 1),
        (58740, 0, 1),
        (58741, 1, 1),
        (58742, 0, 1),
        (58748, 1, 1),
        (58750, 0, 1),
        (58763, 1, 1),
        (58769, 0, 1),
        (58770, 1, 1),
        (58800, 0, 1),
        (58801, 1, 1),
        (58802, 0, 1),
        (58803, 1, 1),
        (58805, 0, 1),
        (58808, 1, 1),
        (58810, 0, 1),
        (58811, 1, 1),
        (58812, 0, 1),
        (58814, 1, 1),
        (58817, 0, 1),
        (58818, 1, 1),
        (58819, 0, 1),
        (58820, 1, 1),
        (84089, 1, 0),
        (99709, 1, 1),
        (99883, 0, 1),
        (99885, 1, 1),
        (99886, 0, 1),
        (99889, 1, 1),
        (99891, 0, 1),
        (99893, 1, 1),
        (99897, 0, 1),
        (99898, 1, 1),
        (99899, 0, 1),
        (99906, 1, 1),
        (99913, 0, 1),
        (99915, 1, 1),
        (99944, 0, 1),
        (99946, 1, 1),
        (99947, 0, 1),
        (99948, 1, 1),
        (99950, 0, 1),
        (99951, 1, 1),
        (99953, 0, 1),
        (99961, 1, 1),
        (99963, 0, 1),
        (99967, 1, 1),
        (127382, 1, 0),
        (146362, 1, 1),
        (146365, 1, 0),
        (146366, 1, 1),
        (146543, 0, 1),
        (146544, 1, 1),
        (146546, 0, 1),
        (146547, 1, 1),
        (146559, 0, 1),
        (146565, 1, 1),
        (146566, 0, 1),
        (146568, 1, 1),
        (146570, 0, 1),
        (146573, 1, 1),
        (146574, 0, 1),
        (146575, 1, 1),
        (146606, 0, 1),
        (146607, 1, 1),
        (146609, 0, 1),
        (146610, 1, 1),
        (146611, 0, 1),
        (146615, 1, 1),
        (146618, 0, 1),
        (146619, 1, 1),
        (146621, 0, 1),
        (146624, 1, 1),
        (146626, 0, 1),
        (146630, 1, 1),
        (146631, 0, 1),
        (146632, 1, 1),
        (146633, 0, 1),
        (146634, 1, 1),
        (180901, 1, 0),
    ];

    /// Ten clicks clockwise out of a spin as fast as a hand turns the knob, taken on
    /// 2026-12-26: about 250 clicks a second here, the shortest 1025 microseconds low. Cut from a
    /// spin of 78 clicks, around its shortest.
    pub const SPIN_CLOCKWISE: &[(u64, u8, u8)] = &[
        (0, 0, 1),
        (2249, 1, 1),
        (2400, 1, 0),
        (2414, 1, 1),
        (2415, 1, 0),
        (2418, 1, 1),
        (2419, 1, 0),
        (2423, 1, 1),
        (2452, 1, 0),
        (2459, 1, 1),
        (2488, 1, 0),
        (2489, 1, 1),
        (2490, 1, 0),
        (2493, 1, 1),
        (2505, 1, 0),
        (2506, 1, 1),
        (2508, 1, 0),
        (2512, 1, 1),
        (6803, 0, 1),
        (8439, 1, 1),
        (8591, 1, 0),
        (8606, 1, 1),
        (8607, 1, 0),
        (8609, 1, 1),
        (8611, 1, 0),
        (8613, 1, 1),
        (8637, 1, 0),
        (8648, 1, 1),
        (8675, 1, 0),
        (8681, 1, 1),
        (8694, 1, 0),
        (8696, 1, 1),
        (8698, 1, 0),
        (8699, 1, 1),
        (11894, 0, 1),
        (13208, 1, 1),
        (13359, 1, 0),
        (13370, 1, 1),
        (13374, 1, 0),
        (13376, 1, 1),
        (13403, 1, 0),
        (13404, 1, 1),
        (13405, 1, 0),
        (13412, 1, 1),
        (13440, 1, 0),
        (13445, 1, 1),
        (13457, 1, 0),
        (13458, 1, 1),
        (13459, 1, 0),
        (13460, 1, 1),
        (13462, 1, 0),
        (13465, 1, 1),
        (16046, 0, 1),
        (17185, 1, 1),
        (17336, 1, 0),
        (17342, 1, 1),
        (17344, 1, 0),
        (17347, 1, 1),
        (17350, 1, 0),
        (17352, 1, 1),
        (17377, 1, 0),
        (17379, 1, 1),
        (17380, 1, 0),
        (17387, 1, 1),
        (17394, 1, 0),
        (17397, 1, 1),
        (17414, 1, 0),
        (17415, 1, 1),
        (17416, 1, 0),
        (17417, 1, 1),
        (17418, 1, 0),
        (17419, 1, 1),
        (17431, 1, 0),
        (17432, 1, 1),
        (17435, 1, 0),
        (17436, 1, 1),
        (17437, 1, 0),
        (17438, 1, 1),
        (17448, 1, 0),
        (17451, 1, 1),
        (17453, 1, 0),
        (17454, 1, 1),
        (19603, 0, 1),
        (20653, 1, 1),
        (20799, 1, 0),
        (20819, 1, 1),
        (20821, 1, 0),
        (20822, 1, 1),
        (20843, 1, 0),
        (20844, 1, 1),
        (20846, 1, 0),
        (20856, 1, 1),
        (20881, 1, 0),
        (20882, 1, 1),
        (20883, 1, 0),
        (20884, 1, 1),
        (20886, 1, 0),
        (20887, 1, 1),
        (20897, 1, 0),
        (20898, 1, 1),
        (20901, 1, 0),
        (20903, 1, 1),
        (20907, 1, 0),
        (20910, 1, 1),
        (20915, 1, 0),
        (20916, 1, 1),
        (20919, 1, 0),
        (20920, 1, 1),
        (22815, 0, 1),
        (23840, 1, 1),
        (23982, 1, 0),
        (23984, 1, 1),
        (23985, 1, 0),
        (23996, 1, 1),
        (23999, 1, 0),
        (24005, 1, 1),
        (24027, 1, 0),
        (24028, 1, 1),
        (24029, 1, 0),
        (24041, 1, 1),
        (24065, 1, 0),
        (24066, 1, 1),
        (24068, 1, 0),
        (24069, 1, 1),
        (24070, 1, 0),
        (24071, 1, 1),
        (24081, 1, 0),
        (24083, 1, 1),
        (24086, 1, 0),
        (24087, 1, 1),
        (24092, 1, 0),
        (24094, 1, 1),
        (24095, 1, 0),
        (24097, 1, 1),
        (24104, 1, 0),
        (24106, 1, 1),
        (25933, 0, 1),
        (27021, 1, 1),
        (27150, 1, 0),
        (27151, 1, 1),
        (27153, 1, 0),
        (27162, 1, 1),
        (27163, 1, 0),
        (27166, 1, 1),
        (27167, 1, 0),
        (27179, 1, 1),
        (27204, 1, 0),
        (27205, 1, 1),
        (27206, 1, 0),
        (27218, 1, 1),
        (27240, 1, 0),
        (27242, 1, 1),
        (27243, 1, 0),
        (27245, 1, 1),
        (27246, 1, 0),
        (27247, 1, 1),
        (27257, 1, 0),
        (27258, 1, 1),
        (27261, 1, 0),
        (27264, 1, 1),
        (27265, 1, 0),
        (27266, 1, 1),
        (27267, 1, 0),
        (27276, 1, 1),
        (27279, 1, 0),
        (27286, 1, 1),
        (29113, 0, 1),
        (30239, 1, 1),
        (30368, 1, 0),
        (30369, 1, 1),
        (30370, 1, 0),
        (30380, 1, 1),
        (30381, 1, 0),
        (30383, 1, 1),
        (30384, 1, 0),
        (30397, 1, 1),
        (30421, 1, 0),
        (30435, 1, 1),
        (30457, 1, 0),
        (30458, 1, 1),
        (30459, 1, 0),
        (30461, 1, 1),
        (30462, 1, 0),
        (30464, 1, 1),
        (30467, 1, 0),
        (30468, 1, 1),
        (30474, 1, 0),
        (30475, 1, 1),
        (30476, 1, 0),
        (30478, 1, 1),
        (30479, 1, 0),
        (30481, 1, 1),
        (30482, 1, 0),
        (30483, 1, 1),
        (30484, 1, 0),
        (30487, 1, 1),
        (30492, 1, 0),
        (30493, 1, 1),
        (30496, 1, 0),
        (30497, 1, 1),
        (30498, 1, 0),
        (30503, 1, 1),
        (32410, 0, 1),
        (32412, 1, 1),
        (32413, 0, 1),
        (33548, 1, 1),
        (33679, 1, 0),
        (33689, 1, 1),
        (33690, 1, 0),
        (33694, 1, 1),
        (33695, 1, 0),
        (33706, 1, 1),
        (33731, 1, 0),
        (33746, 1, 1),
        (33769, 1, 0),
        (33770, 1, 1),
        (33771, 1, 0),
        (33772, 1, 1),
        (33773, 1, 0),
        (33775, 1, 1),
        (33777, 1, 0),
        (33779, 1, 1),
        (33785, 1, 0),
        (33787, 1, 1),
        (33790, 1, 0),
        (33792, 1, 1),
        (33795, 1, 0),
        (33798, 1, 1),
        (33799, 1, 0),
        (33801, 1, 1),
        (33803, 1, 0),
        (33805, 1, 1),
        (33809, 1, 0),
        (33813, 1, 1),
        (35758, 0, 1),
        (36878, 1, 1),
        (37016, 1, 0),
        (37028, 1, 1),
        (37029, 1, 0),
        (37032, 1, 1),
        (37033, 1, 0),
        (37039, 1, 1),
        (37061, 1, 0),
        (37062, 1, 1),
        (37064, 1, 0),
        (37075, 1, 1),
        (37099, 1, 0),
        (37102, 1, 1),
        (37103, 1, 0),
        (37104, 1, 1),
        (37114, 1, 0),
        (37121, 1, 1),
        (37125, 1, 0),
        (37129, 1, 1),
        (37131, 1, 0),
        (37137, 1, 1),
        (37142, 1, 0),
        (37143, 1, 1),
    ];

    /// Ten clicks anticlockwise out of a spin as fast as a hand turns the knob, taken on
    /// 2026-12-26: 66 clicks a second over the cut and 190 at its end, the shortest 1833 microseconds low. Cut from a
    /// spin of 85 clicks, at its fastest.
    pub const SPIN_ANTICLOCKWISE: &[(u64, u8, u8)] = &[
        (0, 1, 0),
        (20744, 1, 1),
        (20745, 1, 0),
        (20749, 1, 1),
        (20934, 0, 1),
        (20936, 1, 1),
        (20949, 0, 1),
        (20959, 1, 1),
        (21002, 0, 1),
        (21003, 1, 1),
        (21004, 0, 1),
        (21008, 1, 1),
        (21013, 0, 1),
        (21019, 1, 1),
        (21020, 0, 1),
        (21025, 1, 1),
        (21026, 0, 1),
        (21028, 1, 1),
        (21029, 0, 1),
        (21030, 1, 1),
        (53022, 1, 0),
        (64770, 1, 1),
        (64773, 1, 0),
        (64776, 1, 1),
        (64958, 0, 1),
        (64959, 1, 1),
        (64961, 0, 1),
        (64962, 1, 1),
        (64975, 0, 1),
        (64984, 1, 1),
        (65023, 0, 1),
        (65026, 1, 1),
        (65027, 0, 1),
        (65030, 1, 1),
        (65036, 0, 1),
        (65038, 1, 1),
        (65039, 0, 1),
        (65044, 1, 1),
        (65045, 0, 1),
        (65047, 1, 1),
        (65048, 0, 1),
        (65054, 1, 1),
        (65233, 1, 0),
        (65234, 1, 1),
        (80566, 1, 0),
        (86336, 1, 1),
        (86338, 1, 0),
        (86339, 1, 1),
        (86523, 0, 1),
        (86526, 1, 1),
        (86534, 0, 1),
        (86535, 1, 1),
        (86538, 0, 1),
        (86539, 1, 1),
        (86540, 0, 1),
        (86545, 1, 1),
        (86546, 0, 1),
        (86552, 1, 1),
        (86586, 0, 1),
        (86587, 1, 1),
        (86588, 0, 1),
        (86593, 1, 1),
        (86595, 0, 1),
        (86596, 1, 1),
        (86598, 0, 1),
        (86600, 1, 1),
        (86601, 0, 1),
        (86605, 1, 1),
        (86606, 0, 1),
        (86608, 1, 1),
        (86610, 0, 1),
        (86612, 1, 1),
        (86613, 0, 1),
        (86617, 1, 1),
        (86856, 1, 0),
        (86863, 1, 1),
        (95435, 1, 0),
        (99415, 1, 1),
        (99417, 1, 0),
        (99420, 1, 1),
        (99599, 0, 1),
        (99601, 1, 1),
        (99606, 0, 1),
        (99608, 1, 1),
        (99609, 0, 1),
        (99611, 1, 1),
        (99613, 0, 1),
        (99614, 1, 1),
        (99615, 0, 1),
        (99628, 1, 1),
        (99660, 0, 1),
        (99661, 1, 1),
        (99662, 0, 1),
        (99666, 1, 1),
        (99670, 0, 1),
        (99671, 1, 1),
        (99673, 0, 1),
        (99696, 1, 1),
        (99928, 1, 0),
        (99929, 1, 1),
        (99930, 1, 0),
        (99937, 1, 1),
        (105795, 1, 0),
        (108913, 1, 1),
        (108916, 1, 0),
        (108918, 1, 1),
        (109091, 0, 1),
        (109099, 1, 1),
        (109103, 0, 1),
        (109124, 1, 1),
        (109151, 0, 1),
        (109153, 1, 1),
        (109154, 0, 1),
        (109158, 1, 1),
        (109159, 0, 1),
        (109191, 1, 1),
        (109426, 1, 0),
        (109427, 1, 1),
        (109428, 1, 0),
        (109434, 1, 1),
        (113758, 1, 0),
        (116252, 1, 1),
        (116254, 1, 0),
        (116256, 1, 1),
        (116430, 0, 1),
        (116431, 1, 1),
        (116432, 0, 1),
        (116435, 1, 1),
        (116436, 0, 1),
        (116440, 1, 1),
        (116441, 0, 1),
        (116444, 1, 1),
        (116446, 0, 1),
        (116461, 1, 1),
        (116487, 0, 1),
        (116495, 1, 1),
        (116496, 0, 1),
        (116521, 1, 1),
        (116522, 0, 1),
        (116529, 1, 1),
        (116764, 1, 0),
        (116771, 1, 1),
        (120138, 1, 0),
        (122203, 1, 1),
        (122205, 1, 0),
        (122207, 1, 1),
        (122378, 0, 1),
        (122380, 1, 1),
        (122381, 0, 1),
        (122384, 1, 1),
        (122385, 0, 1),
        (122392, 1, 1),
        (122394, 0, 1),
        (122396, 1, 1),
        (122397, 0, 1),
        (122411, 1, 1),
        (122433, 0, 1),
        (122435, 1, 1),
        (122436, 0, 1),
        (122480, 1, 1),
        (122714, 1, 0),
        (122715, 1, 1),
        (122716, 1, 0),
        (122720, 1, 1),
        (122721, 1, 0),
        (122724, 1, 1),
        (125588, 1, 0),
        (127505, 1, 1),
        (127508, 1, 0),
        (127509, 1, 1),
        (127682, 0, 1),
        (127696, 1, 1),
        (127698, 0, 1),
        (127715, 1, 1),
        (127736, 0, 1),
        (127738, 1, 1),
        (127739, 0, 1),
        (127783, 1, 1),
        (127969, 1, 0),
        (127970, 1, 1),
        (128019, 1, 0),
        (128026, 1, 1),
        (130804, 1, 0),
        (132650, 1, 1),
        (132653, 1, 0),
        (132654, 1, 1),
        (132830, 0, 1),
        (132832, 1, 1),
        (132833, 0, 1),
        (132834, 1, 1),
        (132835, 0, 1),
        (132836, 1, 1),
        (132837, 0, 1),
        (132841, 1, 1),
        (132848, 0, 1),
        (132849, 1, 1),
        (132850, 0, 1),
        (132860, 1, 1),
        (132861, 0, 1),
        (132862, 1, 1),
        (132887, 0, 1),
        (132894, 1, 1),
        (132896, 0, 1),
        (132897, 1, 1),
        (132898, 0, 1),
        (132902, 1, 1),
        (132905, 0, 1),
        (132930, 1, 1),
        (133163, 1, 0),
        (133171, 1, 1),
        (136039, 1, 0),
        (137872, 1, 1),
        (137874, 1, 0),
        (137875, 1, 1),
        (138052, 0, 1),
        (138053, 1, 1),
        (138055, 0, 1),
        (138056, 1, 1),
        (138057, 0, 1),
        (138063, 1, 1),
        (138064, 0, 1),
        (138066, 1, 1),
        (138070, 0, 1),
        (138072, 1, 1),
        (138073, 0, 1),
        (138082, 1, 1),
        (138084, 0, 1),
        (138085, 1, 1),
        (138107, 0, 1),
        (138114, 1, 1),
        (138115, 0, 1),
        (138151, 1, 1),
        (138389, 1, 0),
        (138397, 1, 1),
    ];
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::recorded::*;
    use super::*;

    /// The edges of one line of a recording: `(time, low)`.
    fn line_of(recording: &[(u64, u8, u8)], clockwise: bool) -> Vec<(u64, bool)> {
        let mut edges = Vec::new();
        let mut level = 1;
        for &(at, gpio8, gpio7) in recording {
            let now = if clockwise { gpio8 } else { gpio7 };
            if now != level {
                edges.push((at, now == 0));
                level = now;
            }
        }
        edges
    }

    /// Replays one line the way the chip sees it. An edge raises the interrupt; the handler
    /// gets round to it `latency_us` later, clears the interrupt, which swallows every edge up
    /// to that moment, and only then looks at the pin.
    fn clicks(edges: &[(u64, bool)], latency_us: u64) -> i32 {
        let mut line = PulseLine::new();
        let mut count = 0;
        let mut next = 0;
        while next < edges.len() {
            let looked_at = edges[next].0 + latency_us;
            let mut low = false;
            while next < edges.len() && edges[next].0 <= looked_at {
                low = edges[next].1;
                next += 1;
            }
            if line.sample(low, looked_at) {
                count += 1;
            }
        }
        count
    }

    /// Net clicks in a recording, clockwise positive.
    fn net(recording: &[(u64, u8, u8)], latency_us: u64) -> i32 {
        clicks(&line_of(recording, true), latency_us)
            - clicks(&line_of(recording, false), latency_us)
    }

    #[test]
    fn the_recordings_count_true_at_every_latency() {
        for latency_us in [0, 1, 5, 15, 40, 100, 300] {
            assert_eq!(net(SLOW_CLOCKWISE, latency_us), 2, "latency {latency_us}");
            assert_eq!(
                net(SLOW_ANTICLOCKWISE, latency_us),
                -2,
                "latency {latency_us}"
            );
            assert_eq!(
                net(FAST_ANTICLOCKWISE, latency_us),
                -4,
                "latency {latency_us}"
            );
            assert_eq!(net(SPIN_CLOCKWISE, latency_us), 10, "latency {latency_us}");
            assert_eq!(
                net(SPIN_ANTICLOCKWISE, latency_us),
                -10,
                "latency {latency_us}"
            );
        }
    }

    /// The fastest spin recorded still counts when the handler is late for a click's fall and
    /// on time for its rise, which makes the pulse look shorter by the difference.
    #[test]
    fn the_shortest_click_recorded_has_room_to_spare() {
        let shortest = 1025;
        let mut line = PulseLine::new();
        assert!(!line.sample(true, 10_000 + 400));
        assert!(line.sample(false, 10_000 + shortest));
    }

    /// The other way round: the handler is on time inside a spike of the quiet line and late
    /// after the train has ended, which makes the train look like one long pulse. These are
    /// the moments from `SPIN_CLOCKWISE` with the handler 136, 104 and 293 microseconds
    /// late, where a threshold of 400 counted a click against the turn.
    #[test]
    fn a_spike_train_served_unevenly_is_still_not_a_click() {
        let mut line = PulseLine::new();
        assert!(!line.sample(true, 30_375));
        assert!(!line.sample(true, 30_484));
        assert!(!line.sample(false, 30_780));

        // The longest train in the recordings, first fall to last rise, with the handler a
        // further 400 microseconds late at its end.
        let mut longest = 0;
        for (recording, quiet_is_clockwise) in [
            (SLOW_CLOCKWISE, false),
            (SLOW_ANTICLOCKWISE, true),
            (FAST_ANTICLOCKWISE, true),
            (SPIN_CLOCKWISE, false),
            (SPIN_ANTICLOCKWISE, true),
        ] {
            let edges = line_of(recording, quiet_is_clockwise);
            let mut began = None;
            let mut last = 0;
            for &(at, low) in &edges {
                if low && began.is_none_or(|_| at - last > 1000) {
                    began = Some(at);
                }
                if !low {
                    longest = longest.max(at - began.unwrap());
                }
                last = at;
            }
        }
        assert!(longest + 400 < MIN_PULSE_US, "longest train {longest}");
    }

    /// The spikes on the line that is not clicking are never clicks of their own.
    #[test]
    fn the_other_line_stays_silent() {
        for latency_us in [0, 5, 15, 40, 100] {
            assert_eq!(clicks(&line_of(SLOW_CLOCKWISE, false), latency_us), 0);
            assert_eq!(clicks(&line_of(SLOW_ANTICLOCKWISE, true), latency_us), 0);
            assert_eq!(clicks(&line_of(FAST_ANTICLOCKWISE, true), latency_us), 0);
        }
        for latency_us in [0, 1, 5, 15, 40, 100, 200, 300] {
            assert_eq!(clicks(&line_of(SPIN_CLOCKWISE, false), latency_us), 0);
            assert_eq!(clicks(&line_of(SPIN_ANTICLOCKWISE, true), latency_us), 0);
        }
    }

    #[test]
    fn a_pulse_counts_by_its_length() {
        let mut line = PulseLine::new();
        assert!(!line.sample(true, 10_000));
        assert!(!line.sample(false, 10_000 + MIN_PULSE_US - 1));

        assert!(!line.sample(true, 20_000));
        assert!(line.sample(false, 20_000 + MIN_PULSE_US));
    }

    #[test]
    fn bounce_inside_a_pulse_does_not_restart_it() {
        let mut line = PulseLine::new();
        assert!(!line.sample(true, 0));
        assert!(!line.sample(true, 400));
        assert!(!line.sample(true, 900));
        assert!(line.sample(false, 1_200));
    }

    #[test]
    fn a_forgotten_pulse_is_not_a_click_and_the_next_one_is() {
        let mut line = PulseLine::new();
        assert!(!line.sample(true, 50_000));
        line.forget();
        // It bounces on, and rises long after: still nothing.
        assert!(!line.sample(true, 120_000));
        assert!(!line.sample(false, 200_000));
        // The next click is a click again.
        assert!(!line.sample(true, 300_000));
        assert!(line.sample(false, 320_000));

        // Forgetting a line that is at rest forgets nothing.
        let mut line = PulseLine::new();
        line.forget();
        assert!(!line.sample(true, 10_000));
        assert!(line.sample(false, 30_000));
    }

    #[test]
    fn a_forgotten_pulse_stays_forgotten_through_its_own_bounce() {
        // The second click of `SLOW_ANTICLOCKWISE`: it falls, bounces high for two
        // microseconds, and stays low for 63 ms. Forgotten during the first 61 microseconds.
        let mut line = PulseLine::new();
        assert!(!line.sample(true, 221_992));
        line.forget();
        assert!(!line.sample(false, 222_053));
        assert!(!line.sample(true, 222_055));
        assert!(!line.sample(false, 285_010));
        // The click after it, 100 ms on, counts.
        assert!(!line.sample(true, 385_000));
        assert!(line.sample(false, 400_000));
    }

    #[test]
    fn a_click_forgotten_in_the_gap_of_its_opening_bounce_stays_forgotten() {
        // `SLOW_ANTICLOCKWISE` again, the countdown ending in the two microseconds the line
        // is high.
        let mut line = PulseLine::new();
        assert!(!line.sample(true, 221_992));
        assert!(!line.sample(false, 222_053));
        line.forget_at(false, false, 222_054);
        assert!(!line.sample(true, 222_055));
        assert!(!line.sample(false, 285_010));
        assert!(!line.sample(true, 385_000));
        assert!(line.sample(false, 400_000));

        // The first click of `SLOW_CLOCKWISE`: 31 microseconds high.
        let mut line = PulseLine::new();
        assert!(!line.sample(true, 0));
        assert!(!line.sample(false, 1));
        line.forget_at(false, false, 15);
        assert!(!line.sample(true, 32));
        assert!(!line.sample(false, 60_041));
    }

    #[test]
    fn only_a_fall_soon_after_a_disowned_rise_is_its_bounce() {
        let disowned = |gap: u64| {
            let mut line = PulseLine::new();
            line.sample(true, 10_000);
            line.forget();
            line.sample(false, 20_000);
            line.sample(true, 20_000 + gap);
            !line.sample(false, 20_000 + gap + 1025)
        };
        assert!(disowned(61));
        assert!(disowned(MIN_PULSE_US - 1));
        assert!(!disowned(MIN_PULSE_US));
        // The fastest spin has its clicks two milliseconds apart and more.
        assert!(!disowned(2000));

        // The same window after a spike that a forgetting found: a fall inside it is taken
        // for that spike's click, a fall at its end is a click of its own.
        let after_a_spike = |gap: u64| {
            let mut line = PulseLine::new();
            line.sample(true, 100);
            line.sample(false, 110);
            line.forget_at(false, false, 120);
            line.sample(true, 110 + gap);
            line.sample(false, 110 + gap + 1025)
        };
        assert!(!after_a_spike(MIN_PULSE_US - 1));
        assert!(after_a_spike(MIN_PULSE_US));
    }

    /// Replays one line as `clicks` does, with the countdown ending at `forget_us`: what
    /// `Encoder::forget` does then is done here, with the line's true level and whether an
    /// edge of it is still waiting.
    fn clicks_with_a_finish(edges: &[(u64, bool)], latency_us: u64, forget_us: u64) -> i32 {
        let mut line = PulseLine::new();
        let mut count = 0;
        let mut next = 0;
        let mut forgot = false;
        while next < edges.len() {
            let mut looked_at = edges[next].0 + latency_us;
            if !forgot && looked_at >= forget_us {
                let before = edges.iter().take_while(|edge| edge.0 <= forget_us);
                let low = before.clone().last().is_some_and(|edge| edge.1);
                let unserved = before.count() > next;
                line.forget_at(low, unserved, forget_us);
                forgot = true;
                looked_at = looked_at.max(forget_us);
            }
            let mut low = false;
            while next < edges.len() && edges[next].0 <= looked_at {
                low = edges[next].1;
                next += 1;
            }
            if line.sample(low, looked_at) {
                count += 1;
            }
        }
        count
    }

    #[test]
    fn a_click_whose_opening_bounce_straddles_the_finish_is_dropped_at_every_latency() {
        for latency_us in [0, 1, 2, 3, 5, 15, 40, 100, 300] {
            // The first click of `SLOW_CLOCKWISE` opens with 1 microsecond low and 31 high.
            for forget_us in [2, 15, 31] {
                assert_eq!(
                    clicks_with_a_finish(&line_of(SLOW_CLOCKWISE, true), latency_us, forget_us),
                    1,
                    "latency {latency_us}, finish at {forget_us}"
                );
            }
            // 2 low and 1 high, in the spin; 61 low and 2 high, in the slow turn back.
            assert_eq!(
                clicks_with_a_finish(&line_of(SPIN_CLOCKWISE, true), latency_us, 32_412),
                9,
                "latency {latency_us}"
            );
            assert_eq!(
                clicks_with_a_finish(&line_of(SLOW_ANTICLOCKWISE, false), latency_us, 222_054),
                1,
                "latency {latency_us}"
            );
        }
    }

    #[test]
    fn a_finish_between_clicks_costs_no_click() {
        for latency_us in [0, 5, 40, 300] {
            // 20 ms into the first click's 60: that click is dropped, the second counts.
            assert_eq!(
                clicks_with_a_finish(&line_of(SLOW_CLOCKWISE, true), latency_us, 20_000),
                1
            );
            // Between the two clicks: both sides keep theirs.
            assert_eq!(
                clicks_with_a_finish(&line_of(SLOW_CLOCKWISE, true), latency_us, 200_000),
                2
            );
        }
    }

    #[test]
    fn a_line_found_low_with_no_fall_on_record_is_forgotten_too() {
        // The fall happened; its edge has not been served when the countdown ends.
        let mut line = PulseLine::new();
        line.forget_at(true, false, 1_000_000);
        assert!(!line.sample(true, 1_000_005));
        assert!(!line.sample(false, 1_020_000));
        // A line found high is left as it is.
        let mut line = PulseLine::new();
        line.forget_at(false, false, 1_000_000);
        assert!(!line.sample(true, 1_000_005));
        assert!(line.sample(false, 1_020_000));
    }

    #[test]
    fn a_rise_with_no_fall_is_nothing() {
        let mut line = PulseLine::new();
        assert!(!line.sample(false, 5));
        assert!(!line.sample(false, 50_000));
    }
}
