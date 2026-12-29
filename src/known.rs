//! What the calculator knows by itself: names for constants and units, atomic weights,
//! and what units are made of. qalc does the sums.

use crate::calc::{Answer, number_len, plain_digit};
use crate::script::{self, Script};

/// Constants by the names people write, what to give qalc for them, and a note.
/// What follows " to " is the unit to show them in, for when they aren't part of a sum.
const CONSTANTS: &[(&str, &str, &str)] = &[
    ("avogadro number|avogadro constant", "avogadro", ""),
    ("planck constant", "planck", ""),
    ("reduced planck constant|dirac constant|hbar", "planck2pi to J*s", ""),
    ("boltzmann constant", "boltzmann", ""),
    ("stefan boltzmann constant|stefan constant", "stefan to W/(m^2*K^4)", ""),
    ("wien displacement constant|wien wavelength displacement constant|wien constant", "wien_displacement", ""),
    ("wien displacement law constant|wien wavelength displacement law constant", "wien_displacement", ""),
    ("wien frequency displacement constant|wien frequency displacement law constant", "wien_frequency", ""),
    ("faraday constant", "faraday", ""),
    ("gas constant|molar gas constant|ideal gas constant|universal gas constant", "gas_constant", ""),
    ("gravitational constant|universal gravitational constant", "newtonian_constant", ""),
    ("newtonian constant of gravitation", "newtonian_constant", ""),
    ("coulomb constant", "coulombs_constant to N*m^2/C^2", ""),
    ("speed of light|speed of light in vacuum|speed of light in a vacuum", "c", ""),
    ("elementary charge|proton charge|charge of a proton", "elementary_charge", ""),
    ("electron charge|charge of an electron", "(-elementary_charge)", ""),
    ("electron mass|mass of an electron|positron mass|mass of a positron", "electron_mass", ""),
    ("proton mass|mass of a proton", "proton_mass", ""),
    ("neutron mass|mass of a neutron", "neutron_mass", ""),
    ("muon mass|mass of a muon", "muon_mass", ""),
    ("tau mass|mass of a tau", "tau_mass", ""),
    ("electron radius|classical electron radius", "classical_electron_radius", ""),
    ("bohr radius", "bohr_radius", ""),
    ("bohr magneton", "bohr_magneton to J/T", ""),
    ("nuclear magneton", "nuclear_magneton to J/T", ""),
    ("rydberg constant", "rydberg", ""),
    ("hartree energy|hartree constant", "hartree_constant", ""),
    ("fine structure constant", "fine_structure", ""),
    ("compton wavelength", "compton_wavelength", ""),
    ("thomson cross section", "thomson_cross_section", ""),
    ("magnetic flux quantum", "magnetic_flux_quantum", ""),
    ("conductance quantum", "conductance_quantum", ""),
    ("josephson constant", "josephson to Hz/V", ""),
    ("von klitzing constant|klitzing constant", "klitzing", ""),
    ("first radiation constant", "first_radiation", ""),
    ("second radiation constant", "second_radiation", ""),
    ("molar mass constant", "molar_mass to g/mol", ""),
    ("atomic mass constant|atomic mass unit", "atomic_mass_constant", ""),
    ("standard gravity|acceleration due to gravity|acceleration of gravity", "standard_gravity", ""),
    ("electric constant|vacuum permittivity|permittivity of free space", "electric_constant to F/m", ""),
    ("magnetic constant|vacuum permeability|permeability of free space", "magnetic_constant to N/A^2", ""),
    ("impedance of free space", "characteristic_impedance", ""),
    ("planck length", "planck_length", ""),
    ("planck mass", "planck_mass", ""),
    ("planck time", "planck_time", ""),
    ("planck temperature", "planck_temperature", ""),
    ("golden ratio", "golden", ""),
    ("luminous efficacy", "(683 lm/W)", "For green light of 540 THz"),
    ("cesium 133 hyperfine transition frequency|caesium 133 hyperfine transition frequency", "(9192631770 Hz)", ""),
    ("cesium hyperfine transition frequency|caesium hyperfine transition frequency", "(9192631770 Hz)", ""),
    ("cesium frequency|caesium frequency", "(9192631770 Hz)", ""),
    ("speed of sound|speed of sound in air", "(343 m/s)", "In dry air at 20 °C"),
    ("speed of sound in water|speed of sound in fresh water", "(1482 m/s)", "In fresh water at 20 °C"),
    ("speed of sound in steel", "(5960 m/s)", "Through a solid block: it's about 5000 m/s along a thin rod"),
    ("galactic year|cosmic year", "(230000000 year) to years", "Roughly: 225 to 250 million"),
    ("cosmological constant", "(1.1E-52 m^-2) to m^-2", "Roughly: it's still being measured"),
];

/// Words that can come before a constant without making it a different one. "Specific gas
/// constant" isn't the gas constant.
const BEFORE: &str = " is are was be by value and or with use using uses so then called as for to equals that this \
     have has get need on in include includes where our its from via into find know what's ";
/// These can too, once they're part of a sum.
const SUM_WORDS: &str = " times x per plus minus over ";

/// It has several meanings, so this needs a note.
pub const JIFFY: &str = "(0.01 s)";

/// Units with names qalc doesn't know. Periods are given in years.
const UNITS: &[(&str, &str)] = &[
    ("metric ton|metric tonne", "tonne"),
    ("short ton", "short_ton"),
    ("long ton", "long_ton"),
    ("light year", "lightyear"),
    ("light second", "light_second"),
    ("light minute", "light_minute"),
    ("light hour", "light_hour"),
    ("nautical mile", "nautical_mile"),
    ("astronomical unit", "astronomical_unit"),
    ("fluid ounce", "fluid_ounce"),
    ("troy ounce", "troy_ounce"),
    ("rankin", "rankine"),
    ("decade", "(10 year)"),
    ("century|centuries", "(100 year)"),
    ("millennium|millennia", "(1000 year)"),
    ("league", "(3 mile)"),
    ("span", "(9 inch)"),
    ("cubit", "(18 inch)"),
    ("smoot", "(67 inch)"),
    ("jiffy|jiffies", JIFFY),
    ("pint", "liquid_pint"),
    ("quart", "liquid_quart"),
    ("cc", "cm^3"),
];
/// Short names of units, where capitals matter: bits, which qalc takes for barns unless it's
/// told, and others the way they get written.
const SHORT: &[(&str, &str)] = &[
    ("lbs", "lb"),
    ("hrs", "hour"),
    ("mins", "min"),
    ("sec", "s"),
    ("secs", "s"),
    ("yrs", "year"),
    ("kgs", "kg"),
    ("Kg", "kg"),
    ("KG", "kg"),
    ("gms", "g"),
    ("kms", "km"),
    ("KM", "km"),
    ("cms", "cm"),
    ("mms", "mm"),
    ("mls", "mL"),
    ("mLs", "mL"),
    ("ML", "mL"),
    ("KJ", "kJ"),
    ("Kj", "kJ"),
    ("KWh", "kWh"),
    ("Hrs", "hour"),
    ("cals", "cal"),
    ("kcals", "kcal"),
    ("kb", "kbit"),
    ("Mb", "Mbit"),
    ("Gb", "Gbit"),
    ("Tb", "Tbit"),
    ("kbps", "(kbit/s)"),
    ("Mbps", "(Mbit/s)"),
    ("Gbps", "(Gbit/s)"),
    ("kBps", "(kB/s)"),
    ("MBps", "(MB/s)"),
    ("GBps", "(GB/s)"),
];
/// How far light goes in one of these: "lightnanosecond".
const LIGHT_TIMES: &[(&str, &str)] = &[
    ("nanosecond", "ns"),
    ("microsecond", "µs"),
    ("millisecond", "ms"),
    ("second", "s"),
    ("minute", "min"),
    ("hour", "hour"),
    ("day", "day"),
    ("week", "week"),
    ("month", "month"),
];

/// Symbols of constants, what to give qalc, and what to say about them. The last part is
/// whether that's all they could mean: c could be anything.
const LETTERS: &[(&str, &str, &str, bool)] = &[
    ("k_B k_b", "boltzmann", "k_B is the Boltzmann constant", true),
    ("N_A N_a Nₐ", "avogadro", "N_A is the Avogadro constant", true),
    ("ε₀ ε_0 ε0", "electric_constant", "ε₀ is the electric constant", true),
    ("μ₀ μ_0 μ0 µ₀ µ_0 µ0", "magnetic_constant", "μ₀ is the magnetic constant", true),
    ("ħ ℏ", "planck2pi", "ħ is the reduced Planck constant", true),
    ("mₑ m_e", "electron_mass", "mₑ is the mass of an electron", true),
    ("mₚ m_p", "proton_mass", "mₚ is the mass of a proton", true),
    ("mₙ m_n", "neutron_mass", "mₙ is the mass of a neutron", true),
    ("c", "c", "c is the speed of light", false),
    ("h", "planck", "h is the Planck constant", false),
    ("G", "newtonian_constant", "G is the gravitational constant", false),
    ("R", "gas_constant", "R is the gas constant", false),
    ("g", "standard_gravity", "g is 9.80665 m/s²", false),
];

/// What units are made of. Short names are left out where they often mean something else.
const MADE_OF: &[(&str, &str)] = &[
    ("newton N", "kg·m/s²"),
    ("joule J", "N·m"),
    ("watt W", "J/s"),
    ("volt V", "J/C"),
    ("ohm Ω", "V/A"),
    ("pascal Pa", "N/m²"),
    ("hertz Hz", "s⁻¹"),
    ("coulomb", "A·s"),
    ("farad", "C/V"),
    ("siemens", "A/V"),
    ("tesla", "N/(A·m)"),
    ("weber Wb", "V·s"),
    ("henry henrie", "V·s/A"),
    ("lux", "lm/m²"),
    ("becquerel Bq", "s⁻¹"),
    ("gray Gy", "J/kg"),
    ("sievert Sv", "J/kg"),
    ("liter litre L", "dm³"),
];

/// Symbols, names and standard atomic weights.
const ELEMENTS: &str = "H hydrogen 1.008 He helium 4.0026 Li lithium 6.94 Be beryllium 9.0122 B boron 10.81 \
    C carbon 12.011 N nitrogen 14.007 O oxygen 15.999 F fluorine 18.998 Ne neon 20.18 Na sodium 22.99 \
    Mg magnesium 24.305 Al aluminum 26.982 Al aluminium 26.982 Si silicon 28.085 P phosphorus 30.974 S sulfur 32.06 \
    S sulphur 32.06 Cl chlorine 35.45 Ar argon 39.95 K potassium 39.098 Ca calcium 40.078 Sc scandium 44.956 \
    Ti titanium 47.867 V vanadium 50.942 Cr chromium 51.996 Mn manganese 54.938 Fe iron 55.845 Co cobalt 58.933 \
    Ni nickel 58.693 Cu copper 63.546 Zn zinc 65.38 Ga gallium 69.723 Ge germanium 72.63 As arsenic 74.922 \
    Se selenium 78.971 Br bromine 79.904 Kr krypton 83.798 Rb rubidium 85.468 Sr strontium 87.62 Y yttrium 88.906 \
    Zr zirconium 91.224 Nb niobium 92.906 Mo molybdenum 95.95 Tc technetium 98 Ru ruthenium 101.07 Rh rhodium 102.905 \
    Pd palladium 106.42 Ag silver 107.868 Cd cadmium 112.414 In indium 114.818 Sn tin 118.71 Sb antimony 121.76 \
    Te tellurium 127.6 I iodine 126.904 Xe xenon 131.293 Cs cesium 132.905 Cs caesium 132.905 Ba barium 137.327 \
    La lanthanum 138.905 Ce cerium 140.116 Pr praseodymium 140.908 Nd neodymium 144.242 Pm promethium 145 \
    Sm samarium 150.36 Eu europium 151.964 Gd gadolinium 157.25 Tb terbium 158.925 Dy dysprosium 162.5 \
    Ho holmium 164.93 Er erbium 167.259 Tm thulium 168.934 Yb ytterbium 173.045 Lu lutetium 174.967 Hf hafnium 178.49 \
    Ta tantalum 180.948 W tungsten 183.84 Re rhenium 186.207 Os osmium 190.23 Ir iridium 192.217 Pt platinum 195.084 \
    Au gold 196.967 Hg mercury 200.592 Tl thallium 204.38 Pb lead 207.2 Bi bismuth 208.98 Po polonium 209 \
    At astatine 210 Rn radon 222 Fr francium 223 Ra radium 226 Ac actinium 227 Th thorium 232.038 Pa protactinium 231.036 \
    U uranium 238.029 Np neptunium 237 Pu plutonium 244 Am americium 243 Cm curium 247 Bk berkelium 247 \
    Cf californium 251 Es einsteinium 252 Fm fermium 257 Md mendelevium 258 No nobelium 259 Lr lawrencium 266";

/// Something found by name in a sum.
pub struct Named {
    /// How much of the text it takes up.
    pub len: usize,
    pub qalc: String,
    pub note: Option<&'static str>,
}

/// The constant or molar mass that is named at `at` in `text`. Outside a sum, there can't be
/// anything before it that changes the answer: "half the electron mass", "x * gas constant".
pub fn named(text: &str, at: usize, in_sum: bool) -> Option<Named> {
    let mut left = &text[..at];
    if left.ends_with(|c: char| c.is_alphanumeric() || "_-–.'’".contains(c)) {
        return None;
    }
    let mut part = false;
    let word = loop {
        left = left.trim_end();
        let word = left.rsplit(|c: char| !c.is_alphanumeric() && c != '\'').next().unwrap_or_default();
        if !["the", "a", "an", "of"].contains(&word.to_lowercase().as_str()) {
            break word.to_lowercase();
        }
        part |= word == "of";
        left = &left[..left.len() - word.len()];
    };
    if word.contains(char::is_alphabetic) {
        let fine = |list: &str| list.contains(&format!(" {word} "));
        if !fine(BEFORE) && !(in_sum && fine(SUM_WORDS)) {
            return None;
        }
    } else if !in_sum {
        let bullet = ["-", "*", "+"].contains(&left.trim_start()) || left.ends_with("**");
        if !bullet && left.ends_with(|c| "+-*/^×÷·√%".contains(c)) || part && !word.is_empty() {
            return None;
        }
    }
    let rest = &text[at..];
    let longest = CONSTANTS
        .iter()
        .filter_map(|(names, qalc, note)| Some((names.split('|').filter_map(|n| phrase(rest, n)).max()?, qalc, note)))
        .max_by_key(|(len, ..)| *len);
    if let Some((len, qalc, note)) = longest {
        return Some(Named { len, qalc: (*qalc).to_owned(), note: Some(*note).filter(|n| !n.is_empty()) });
    }
    molar_mass(rest)
}

/// The unit at `at` in `text`, if it's one that qalc has another name for, or none.
pub fn unit(text: &str, at: usize) -> Option<(usize, String)> {
    if text[..at].ends_with(|c: char| c.is_alphabetic() || c == '_') {
        return None;
    }
    if secant(text, at) {
        return None;
    }
    let rest = &text[at..];
    let named = UNITS.iter().find_map(|(names, qalc)| {
        names.split('|').find_map(|name| phrase(rest, name)).map(|len| (len, (*qalc).to_owned()))
    });
    let short = || {
        let word = &rest[..rest.find(|c: char| !c.is_alphanumeric() || script::kind(c).is_some()).unwrap_or(rest.len())];
        SHORT.iter().find(|(short, _)| *short == word).map(|(short, qalc)| (short.len(), (*qalc).to_owned()))
    };
    let light = || {
        let time = rest.strip_prefix("light").or(rest.strip_prefix("Light"))?;
        let start = rest.len() - time.trim_start_matches([' ', '-']).len();
        let (name, short) = LIGHT_TIMES.iter().find(|(name, _)| phrase(&rest[start..], name).is_some())?;
        Some((start + phrase(&rest[start..], name)?, format!("(c*1 {short})")))
    };
    named.or_else(short).or_else(light)
}

/// Whether `text` starts with one of the units that qalc has no name for, as `unit` puts them.
pub fn has_no_name(text: &str) -> bool {
    let mut all = UNITS.iter().chain(SHORT).map(|(_, qalc)| *qalc).filter(|qalc| qalc.starts_with('('));
    text.starts_with("(c*1 ") || all.any(|qalc| text.starts_with(qalc))
}

/// Whether the "sec" at `at` is the one of sec(60°), and not of 30 sec.
pub fn secant(text: &str, at: usize) -> bool {
    let Some(rest) = text[at..].strip_prefix("sec") else { return false };
    let power = rest.trim_start_matches(|c| script::kind(c) == Some(Script::Super));
    let power = power.strip_prefix('^').map_or(power, |p| p.trim_start_matches(|c: char| c == '-' || c.is_ascii_digit()));
    let counted = text[..at].trim_end().ends_with(|c: char| c.is_alphanumeric());
    let Some(inside) = power.strip_prefix('(') else {
        // sec 60°
        let angle = power.strip_prefix(' ').unwrap_or_default();
        let number = number_len(angle);
        return number > 0 && angle[number..].starts_with('°') && !counted;
    };
    let inside = &inside[..inside.find(')').unwrap_or(inside.len())];
    let angle = inside.contains(['°', 'π', 'x', 'θ']) || inside.contains("pi") || inside.contains("deg") || inside.contains("rad");
    angle || !counted
}

/// The constant that `name` is the symbol of.
pub fn symbol(name: &str) -> Option<(&'static str, &'static str, bool)> {
    let (_, qalc, about, sure) = LETTERS.iter().find(|(names, ..)| names.split(' ').any(|n| n == name))?;
    Some((qalc, about, *sure))
}

/// What the k of a formula is, if the letters around it say so.
pub fn either_k(formula: &str) -> Option<(&'static str, &'static str, bool)> {
    let is = |letters: &[&str]| letters.iter().any(|l| formula.contains(l));
    if is(&["q", "Q"]) {
        return Some(("coulombs_constant", "k is Coulomb's constant", false));
    }
    is(&["kT", "k T", "k_BT"]).then_some(("boltzmann", "k is the Boltzmann constant", false))
}

/// Swap names for what qalc calls them. Also returns a note about one of them, and whether
/// a name was all there was.
pub fn fill_in(sum: &str) -> (String, Option<&'static str>, bool) {
    let mut out = String::new();
    let (mut note, mut whole) = (None, false);
    let mut at = 0;
    while let Some(c) = sum[at..].chars().next() {
        if c.is_alphabetic() && !sum[..at].ends_with(|c: char| c.is_alphabetic() || c == '_') {
            if let Some(found) = named(sum, at, true) {
                if out.to_lowercase().ends_with("the ") {
                    out.truncate(out.len() - 4);
                }
                whole = sum.trim().len() == found.len;
                let part = if whole { &found.qalc } else { found.qalc.split(" to ").next().unwrap_or_default() };
                out.push_str(part);
                note = found.note.or(note);
                at += found.len;
                continue;
            }
            // The M of "2 M", rather than a million of something.
            let molar = ["mM", "M"].iter().find(|m| sum[at..].strip_prefix(**m).is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_')));
            if let Some(m) = molar && sum[..at].strip_suffix(' ').is_some_and(|b| b.ends_with(|c: char| c.is_ascii_digit())) {
                out += if *m == "M" { "molar" } else { "millimolar" };
                at += m.len();
                continue;
            }
            if let Some((len, qalc)) = unit(sum, at) {
                out.push_str(&qalc);
                at += len;
                continue;
            }
        }
        out.push(c);
        at += c.len_utf8();
    }
    (out, note, whole)
}

/// How much of the start of `text` is `phrase`. "Avogadro's", "Avogadros" and "Avogadro" are
/// the same, and so are "fine-structure" and "fine structure".
fn phrase(text: &str, phrase: &str) -> Option<usize> {
    let mut at = 0;
    let mut words = phrase.split(' ').peekable();
    while let Some(word) = words.next() {
        text.get(at..at + word.len()).filter(|part| part.eq_ignore_ascii_case(word))?;
        at += word.len();
        let more = words.peek().is_some();
        let endings: &[&str] = if more { &["'s", "’s", "s'", "s’", "s", ""] } else { &["s", ""] };
        at += endings.iter().find_map(|end| {
            let after = text[at..].strip_prefix(end)?;
            (!after.starts_with(|c: char| c.is_alphanumeric() || c == '_')).then_some(end.len())
        })?;
        let rest = &text[at..];
        if more {
            let spaces = rest.len() - rest.trim_start_matches(' ').len();
            at += match rest.chars().next()? {
                ' ' => spaces,
                c @ ('-' | '–') => c.len_utf8(),
                _ => return None,
            };
        } else if rest.strip_prefix('-').is_some_and(|r| r.starts_with(char::is_alphabetic)) {
            return None;
        }
    }
    Some(at)
}

/// "Molar mass of" an element or a formula such as Ca(OH)₂, in g/mol.
fn molar_mass(text: &str) -> Option<Named> {
    let starts = ["molar mass of", "molecular mass of", "molecular weight of", "atomic mass of", "atomic weight of"];
    let start = starts.iter().find_map(|s| phrase(text, s))?;
    let rest = &text[start..];
    let what = rest.trim_start();
    let word = &what[..what.find(|c: char| !c.is_alphanumeric()).unwrap_or(what.len())];
    let by_name = elements().find(|(_, name, _)| word.eq_ignore_ascii_case(name));
    let (len, mass) = match by_name {
        Some((.., mass)) => (word.len(), mass),
        None => formula(what)?,
    };
    if what.len() == rest.len() || what[len..].starts_with(char::is_alphanumeric) {
        return None;
    }
    let pairs = by_name.is_some_and(|(symbol, ..)| ["H", "N", "O", "F", "Cl", "Br", "I"].contains(&symbol));
    let mass = format!("{mass:.3}");
    Some(Named {
        len: start + rest.len() - what.len() + len,
        qalc: format!("({} g/mol)", mass.trim_end_matches('0').trim_end_matches('.')),
        note: pairs.then_some("For one atom: O₂ has two"),
    })
}

fn elements() -> impl Iterator<Item = (&'static str, &'static str, f64)> {
    let mut words = ELEMENTS.split_whitespace();
    std::iter::from_fn(move || Some((words.next()?, words.next()?, words.next()?.parse().ok()?)))
}

/// How much of the start of `text` is a chemical formula, and what it adds up to.
fn formula(text: &str) -> Option<(usize, f64)> {
    let (mut at, mut total) = group(text)?;
    // The charge weighs next to nothing.
    at += text[at..].find(|c| script::kind(c) != Some(Script::Super)).unwrap_or(text.len() - at);
    // Water in crystals, as in CuSO₄·5H₂O.
    if let Some(water) = text[at..].strip_prefix('·') {
        let (len, times) = count(water);
        let (more, mass) = formula(&water[len..])?;
        at += '·'.len_utf8() + len + more;
        total += times * mass;
    }
    Some((at, total))
}

fn group(text: &str) -> Option<(usize, f64)> {
    let (mut at, mut total) = (0, 0.0);
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let (len, mass) = if let Some(inside) = rest.strip_prefix('(') {
            let (len, mass) = group(inside)?;
            inside[len..].strip_prefix(')')?;
            (len + 2, mass)
        } else if c.is_ascii_uppercase() {
            let len = 1 + rest[1..].bytes().take_while(u8::is_ascii_lowercase).count();
            (len, elements().find(|(symbol, ..)| *symbol == &rest[..len])?.2)
        } else {
            break;
        };
        let (digits, times) = count(&rest[len..]);
        at += len + digits;
        total += times * mass;
    }
    (at > 0).then_some((at, total))
}

/// The number that `text` starts with, in normal or small digits. 1 if there isn't one.
fn count(text: &str) -> (usize, f64) {
    let digits: Vec<char> = text.chars().take_while(|c| plain_digit(*c).is_some()).collect();
    let number: String = digits.iter().filter_map(|c| plain_digit(*c)).collect();
    (digits.iter().map(|c| c.len_utf8()).sum(), number.parse().unwrap_or(1.0))
}

/// Whether a sum is nothing but 0/0.
pub fn zero_over_zero(sum: &str) -> bool {
    let zero = |s: &str| s.trim().parse() == Ok(0.0);
    sum.split_once(['/', '÷']).is_some_and(|(top, bottom)| zero(top) && zero(bottom))
}

/// Answers that don't need qalc, for what `line` ends with.
pub fn answer(line: &str) -> Option<Answer> {
    let line = line.trim();
    // King Crimson, 1981. It's an anagram.
    let song = "Thela Hun Ginjeet";
    if line.to_ascii_lowercase().ends_with(&song.to_ascii_lowercase()) {
        return Some(Answer::new(song, "Heat In The Jungle"));
    }
    if line == "i" {
        return Some(Answer::new("i", "√-1"));
    }
    made_of(line)
}

/// What the unit at the end of `line` is made of: "1 ohm" is 1 V/A.
fn made_of(line: &str) -> Option<Answer> {
    let unit = line.rsplit(|c: char| !c.is_alphabetic()).next().filter(|u| !u.is_empty())?;
    let (_, parts) = MADE_OF.iter().find(|(names, _)| {
        names.split(' ').any(|name| unit == name || (name.len() > 2 && unit.to_lowercase().trim_end_matches('s') == name.trim_end_matches('s')))
    })?;
    let before = line[..line.len() - unit.len()].trim_end();
    let number = before.rsplit(|c: char| !c.is_ascii_digit() && !".,".contains(c)).next()?;
    let start = before[..before.len() - number.len()].trim_end();
    let bullet = ["-", "*", ">"].contains(&start);
    if number_len(number) != number.len() || number.is_empty() || !(bullet || start.is_empty() || start.ends_with([':', '=', ',', '.']) || ends_with_word(start)) {
        return None;
    }
    Some(Answer::new(&format!("{number} {unit}"), &format!("{number} {parts}")))
}

/// Not a single letter, which would be part of a sum.
fn ends_with_word(text: &str) -> bool {
    text.chars().rev().take_while(|c| c.is_alphabetic()).count() > 1
}

/// What dividing by zero looks like.
pub const GARBLE: &str = "░▒▓█▄▀‡§¿ß¶Øæ÷±¤ÐÞ×µ¬∞∅√≠#%&@?";

pub fn garble(mut seed: u64) -> String {
    let from: Vec<char> = GARBLE.chars().collect();
    (0..24)
        .map(|_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            from[(seed >> 33) as usize % from.len()]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(text: &str) -> Option<String> {
        named(text, 0, false).filter(|n| n.len == text.len()).map(|n| n.qalc)
    }

    #[test]
    fn constants_by_name() {
        for (text, qalc) in [
            ("Avogadro's number", "avogadro"),
            ("avogadros number", "avogadro"),
            ("Planck’s constant", "planck"),
            ("boltzmann constant", "boltzmann"),
            ("Stefan-Boltzmann constant", "stefan to W/(m^2*K^4)"),
            ("stefan–boltzmann constant", "stefan to W/(m^2*K^4)"),
            ("molar gas constant", "gas_constant"),
            ("fine-structure constant", "fine_structure"),
            ("speed of sound in air", "(343 m/s)"),
            ("caesium-133 hyperfine transition frequency", "(9192631770 Hz)"),
        ] {
            assert_eq!(whole(text).as_deref(), Some(qalc), "{text}");
        }
        // A longer name is something else, unless it's in the list too.
        for (text, name) in [
            ("stefan-boltzmann constant", "boltzmann constant"),
            ("specific gas constant", "gas constant"),
            ("Richardson-Planck constant", "Planck constant"),
            ("effective electron mass", "electron mass"),
            ("half the electron mass", "electron mass"),
            ("the inverse of the gas constant", "gas constant"),
        ] {
            assert!(named(text, text.find(name).unwrap(), false).is_none(), "{text}");
        }
        assert!(named("so it is the gas constant", 13, false).is_some() && named("2 * gas constant", 4, true).is_some());
        assert!(named("the value of the gas constant", 17, false).is_some());
        assert!(named("20% of the gas constant", 11, true).is_some() && named("20% of the gas constant", 11, false).is_none());
        assert!(whole("gas constantly").is_none() && whole("planck - constant").is_none());
    }

    #[test]
    fn every_name_is_only_listed_once() {
        let mut names: Vec<&str> = CONSTANTS.iter().flat_map(|(n, ..)| n.split('|')).collect();
        let all = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all);
    }

    #[test]
    fn swaps_names_in_sums() {
        for (sum, filled) in [
            ("avogadros number / 4", "avogadro / 4"),
            ("2 * Stefan-Boltzmann constant", "2 * stefan"),
            ("5.3 decades in years", "5.3 (10 year) in years"),
            ("1 metric ton in pounds", "1 tonne in pounds"),
            ("36 g / molar mass of H₂O", "36 g / (18.015 g/mol)"),
            ("5 km in miles", "5 km in miles"),
            ("20% of the speed of light", "20% of c"),
        ] {
            assert_eq!(fill_in(sum).0, filled);
        }
        assert!(fill_in("gas constant").2 && !fill_in("2 * gas constant").2);
    }

    #[test]
    fn molar_masses() {
        for (text, mass) in [
            ("molar mass of carbon", "(12.011 g/mol)"),
            ("molar mass of H2O", "(18.015 g/mol)"),
            ("Molar mass of Ca(OH)₂", "(74.092 g/mol)"),
            ("molar mass of Cr₂O₇²⁻", "(215.985 g/mol)"),
            ("molar mass of CuSO₄·5H₂O", "(249.677 g/mol)"),
            ("molecular weight of C6H12O6", "(180.156 g/mol)"),
            ("molar mass of CO", "(28.01 g/mol)"),
            ("molar mass of Co", "(58.933 g/mol)"),
        ] {
            assert_eq!(whole(text).as_deref(), Some(mass), "{text}");
        }
        for text in ["molar mass of", "molar mass of Xx", "molar mass of air", "molar mass of H₂Oh", "molar mass of Ca(OH"] {
            assert!(named(text, 0, false).is_none(), "{text}");
        }
        assert!(named("molar mass of oxygen", 0, false).unwrap().note.is_some());
        assert_eq!(elements().count(), 103 + 3);
    }

    #[test]
    fn answers_without_qalc() {
        for (line, wanted) in [
            ("1 ohm", "1 ohm = 1 V/A"),
            ("- 5 N", "5 N = 5 kg·m/s²"),
            ("Force: 2.5 newtons", "2.5 newtons = 2.5 kg·m/s²"),
            ("thela hun ginjeet", "Thela Hun Ginjeet = Heat In The Jungle"),
            ("i", "i = √-1"),
        ] {
            assert_eq!(answer(line).map(|a| a.line()).as_deref(), Some(wanted), "{line}");
        }
        for line in ["", "ohm", "x + 1 ohm", "3*1 ohm", "5 km", "5 C", "hi", "1,2 ohm", "v2 N", "x 5 N"] {
            assert!(answer(line).is_none(), "{line}");
        }
        assert_ne!(garble(1), garble(2));
    }
}
