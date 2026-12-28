//! Easter eggs: silly things to say back when the calculator has nothing to offer.

/// Something silly to say back.
#[derive(Debug, PartialEq)]
pub struct Egg {
    /// What it's an answer to, tidied up, e.g. "sudo make me a sandwich".
    pub reading: &'static str,
    pub answer: &'static str,
}

struct Entry {
    /// What to type. There can be several, split by "|".
    reading: &'static str,
    answer: &'static str,
    /// Other wordings, split by "|". One starting with "?" may follow "what is", "what's" or "the".
    also: &'static str,
    /// Also offered in grey without "=". Only for lines nobody types by accident.
    offered: bool,
}

const fn egg(reading: &'static str, also: &'static str, answer: &'static str) -> Entry {
    Entry { reading, answer, also, offered: false }
}

const fn offered(reading: &'static str, also: &'static str, answer: &'static str) -> Entry {
    Entry { reading, answer, also, offered: true }
}

/// Starless has its own rule: it only has to be the last word.
const STARLESS: Egg = Egg { reading: "starless", answer: "and bible black" };

/// No egg is longer than this, so longer lines aren't looked at.
const LONGEST: usize = 160;

const EGGS: &[Entry] = &[
    // Sandwiches (xkcd 149) and swallows
    egg("make me a sandwich", "", "What? Make it yourself."),
    offered("sudo make me a sandwich", "", "Okay."),
    egg(
        "airspeed velocity of an unladen swallow",
        "?airspeed velocity of an unladen swallow|?air speed velocity of an unladen swallow|\
         ?airspeed of an unladen swallow|?air speed of an unladen swallow|\
         ?airspeed velocity of a unladen swallow|unladen swallow",
        "What do you mean? An African or European swallow?",
    ),
    egg(
        "airspeed of an unladen african swallow",
        "?airspeed velocity of an unladen african swallow|?air speed velocity of an unladen african swallow|\
         ?air speed of an unladen african swallow|unladen african swallow|african swallow|an african swallow|african",
        "African swallows are non-migratory. No coconuts.",
    ),
    egg(
        "airspeed of an unladen european swallow",
        "?airspeed velocity of an unladen european swallow|?air speed velocity of an unladen european swallow|\
         ?air speed of an unladen european swallow|unladen european swallow|european swallow|a european swallow",
        "About 11 m/s. Coconut not included.",
    ),
    // Editors
    egg("vim", "", "A fine way to never leave. Try nano."),
    egg("vi", "", "Six, or an editor. Six is more useful."),
    egg("neovim", "nvim", "Now you can be stuck with plugins."),
    egg(
        "how to exit vim",
        "how do i exit vim|how do you exit vim|how to quit vim|how do i quit vim|exit vim|quit vim",
        "Hold the power button. Or just use nano.",
    ),
    offered(":q", "", "E37: No write since last change."),
    offered(":wq", "", "You're safe now. This is not vim."),
    offered(":q!", "", "Escaped! Your changes didn't."),
    egg(":help", "", "Help is Ctrl+G in nano."),
    egg("vim vs nano", "nano vs vim|vim or nano|nano or vim", "nano. It even tells you how to leave."),
    egg("vim vs emacs", "emacs vs vim|vim or emacs|emacs or vim", "While they argue, nano users finish their notes."),
    egg("emacs", "", "A great operating system, lacking a decent editor."),
    egg("nano", "gnu nano", "Excellent taste. (Also a billionth.)"),
    offered("i love vim", "", "but nobody loves me back"),
    offered("i use vim btw", "btw i use vim", "because nobody loves me"),
    egg("hjkl", "", "USE YOUR ARROW KEYS"),
    // Unix, Linux and Arch
    offered("i use arch btw", "i use arch|btw i use arch", "\n yeah we know"),
    offered("sudo rm -rf /", "sudo rm -rf /*", "Nice try. Your notes are staying."),
    egg("rm -rf /", "rm -rf /*", "Permission denied. Phew."),
    egg("sudo", "", "With great power comes great responsibility."),
    offered("sudo !!", "", "be quiet, bigmouth"),
    egg("man woman", "", "No manual entry for woman"),
    offered("man man", "", "is an American experimental rock band from Philadelphia currently based in Brooklyn. Lead singer, songwriter, multi-instrumentalist Honus Honus (Ryan Kattner) is accompanied by a revolving collective of multi-instrumentalist musicians and vocalists. The usage of monikers/nicknames is a Dadaist nod to aliases assumed by musicians such as The Edge."),
    egg("make love", "", "make: *** No rule to make target 'love'.  Stop."),
    egg("hello world", "", "hi!"),
    // Package managers. Real words (apt, snap, brew…) need a command after them: "apt = suitable" is a note.
    egg(
        "apt-get|apt-get moo|apt-get install|apt-get update|apt-get upgrade|\
         sudo apt-get install|sudo apt-get update|sudo apt-get upgrade|\
         apt moo|apt install|apt update|apt upgrade|sudo apt install|sudo apt update|sudo apt upgrade|\
         dnf|dnf install|dnf update|dnf upgrade|sudo dnf install|sudo dnf update|sudo dnf upgrade|\
         yum install|yum update|sudo yum install|sudo yum update|\
         zypper|zypper install|zypper dup|sudo zypper install|sudo zypper dup|\
         apk add|apk upgrade|sudo apk add|sudo apk upgrade|\
         emerge --sync|sudo emerge --sync|xbps-install|xbps-install -su|sudo xbps-install -su|\
         nix-env|nix-env -i|guix install|eopkg|eopkg install|sudo eopkg install|slackpkg|\
         snap install|sudo snap install|flatpak|flatpak install|flatpak update|\
         pkg install|sudo pkg install|port install|sudo port install|\
         brew install|brew update|brew upgrade|winget|winget install|winget upgrade|\
         choco install|choco upgrade|scoop install|scoop update",
        "",
        "pacman is better",
    ),
    egg("yay -s|yay -syu|paru|paru -s|paru -syu", "", "that's just pacman with extra steps"),
    egg("pacman -syu", "sudo pacman -syu", "that's the spirit."),
    egg(
        "year of the linux desktop",
        "?year of the linux desktop|when is the year of the linux desktop",
        "Next year. Definitely next year.",
    ),
    egg(":(){ :|:& };:", "", "NO NO NO NO NO NO NO oh wait this isn't a terminal dipshit"),
    egg("ping", "", "pong"),
    // Games and films
    egg("xyzzy", "plugh", "Nothing happens."),
    egg("there is no cowlevel", "there is no cow level", "false"),
    egg("do a barrel roll", "", "Press Z or R twice."),
    offered("open the pod bay doors", "open the pod bay doors hal", "I'm sorry, Dave. I'm afraid I can't do that."),
    offered("the cake is", "", "a lie"),
    egg("hello there", "", "General Kenobi!"),
    egg("may the force be with you", "", "And with you.\nF = ma"),
    egg("beam me up", "beam me up scotty", "Transporter's down. Take the stairs."),
    // Hitchhiker's Guide
    egg(
        "answer to life the universe and everything",
        "?answer to life the universe and everything|?answer to the ultimate question|life the universe and everything",
        "42",
    ),
    egg("meaning of life", "?meaning of life", "42. what was the question again?"),
    offered("dont panic", "", "and always know where your towel is"),
    offered("so long and thanks", "", "for all the fish!"),
    egg("vogon poetry", "", "Please, no."),
    // Monty Python
    egg("nobody expects", "noone expects|no one expects", "The Spanish Inquisition!"),
    offered("we are the knights who say", "knights who say|the knights who say", "Ni!"),
    egg("what have the romans ever done for us", "", "Well, apart from the aqueducts…"),
    egg("tis but a scratch", "its just a flesh wound|just a flesh wound", "Your arm's off!"),
    egg("dead parrot", "the dead parrot", "It's not dead. It's resting."),
    egg("what is your favourite colour", "what is your favorite color", "Blue. No, yel-AAAAAAAAAAAAAAAAAAAAAA"),
    egg("spam", "", "Spam, spam, spam, egg and spam."),
    egg("bring out your dead", "", "I'm not dead yet!"),
    // King Crimson and other prog
    egg("21st century schizoid man", "twenty first century schizoid man", "Cat's foot, iron claw"),
    offered("in the court of", "", "the CRIMSON KIIIIIIINGG"),
    offered("larks tongues in", "", "aspic"),
    offered("one more red", "", "nightmare"),
    egg("elephant talk", "", "Talk, it's only talk"),
    offered("frame by", "", "frame"),
    offered("close to the edge", "", ", down by a river"),
    offered("the dark side of", "", "the Moon"),
    egg("tarkus", "", "Half armadillo, half tank."),
    offered(
        "neil peart|carl palmer|john bonham|jeff beck|freddie mercury|michael jackson|alex lifeson|\
         terry bozzio|tony levin|robert fripp|bill bruford|adrian belew|john wetton|michael giles|geddy lee|keith emerson|\
         greg lake|chris squire|david gilmour|buddy rich|gavin harrison|danny carey|vinnie colaiuta|\
         mike portnoy|mike mangini|john petrucci|allan holdsworth|frank zappa|chick corea|\
         b.b. king|bb king|carole king",
        "",
        "is King",
    ),
    offered(
        "anika nilles|karen carpenter|jennifer batten|tal wilkenfeld|rhonda smith|sheila e|\
         cindy blackman santana|cindy blackman|viola smith|carol kaye|sister rosetta tharpe|nancy wilson|\
         orianthi|kate bush|annie haslam|aretha franklin|brian may|roger taylor|john deacon",
        "",
        "is Queen",
    ),
    offered("george michael", "", "is gay"),
    offered("john patitucci", "john patituci", "is not John Petrucci"),
    // xkcd
    egg("import antigravity", "", "You're flying!"),
    egg("someone is wrong on the internet", "", "This is important. Bed can wait."),
    egg("little bobby tables", "bobby tables", "Sanitise your database inputs."),
    offered("badgers badgers badgers badgers badgers badgers badgers badgers badgers badgers badgers badgers", "", "mushroom, mushroom!"),
    // School, maths and science
    offered("pemdas", "", "is blasphemy"),
    egg(
        "will this be on the test",
        "is this on the test|will this be on the exam",
        "Yes. Especially the bit you skipped.",
    ),
    egg("is it friday yet", "is it friday", "Not soon enough."),
    egg("are we there yet", "", "No."),
    egg("find x", "", "There it is → x"),
    egg("why is six afraid of seven", "why was six afraid of seven", "Because seven eight nine."),
    egg("six seven!", "", "kill yourself"),
    egg("the mitochondria", "mitochondria", "is the powerhouse of the cell"),
    egg("tell me a chemistry joke", "chemistry joke", "All the good ones argon."),
    egg("tell me a joke", "", "A photon has no luggage. It's travelling light."),
    offered("knock knock", "", "Who's there?"),
    egg("schrodingers cat", "schrödingers cat", "Alive and dead until you look."),
    // misc
    offered("what do i do", "", "PANIC."),
    offered("chatgpt how do i", "", "get a romantic partner?"),
];

/// For what's in front of a "=" that has just been typed. `line` is the line without the "=".
pub fn answer(line: &str) -> Option<Egg> {
    if ends_starless(line) {
        return Some(STARLESS);
    }
    find(line).map(|(reading, e)| Egg { reading, answer: e.answer })
}

/// For a line that has no "=": what to offer after it in grey. `line` is the line up to the cursor.
/// Only the text to add, without a space in front.
pub fn offer(line: &str) -> Option<&'static str> {
    if ends_starless(line) {
        return Some(STARLESS.answer);
    }
    // More than one space at the end means they've moved on.
    if line.ends_with("  ") {
        return None;
    }
    find(line).filter(|(_, e)| e.offered).map(|(_, e)| e.answer)
}

fn ends_starless(line: &str) -> bool {
    let line = line.strip_suffix(' ').unwrap_or(line);
    let word = STARLESS.reading.as_bytes();
    let Some(start) = line.len().checked_sub(word.len()) else { return false };
    // Compared as bytes, so a start in the middle of a character can't panic.
    line.as_bytes()[start..].eq_ignore_ascii_case(word)
        && line[..start].chars().next_back().is_none_or(|c| c.is_whitespace() || "(\"“'*_".contains(c))
}

/// The egg for a line, and which of its readings to call it.
fn find(line: &str) -> Option<(&'static str, &'static Entry)> {
    let line = without_marker(line.trim());
    if line.len() > LONGEST {
        return None;
    }
    let typed = tidy(line);
    // As typed first, so ":q!" isn't taken for ":q".
    let bare = typed.trim_end_matches(['?', '!', '.', ' ']);
    lookup(&typed).or_else(|| lookup(bare))
}

fn lookup(typed: &str) -> Option<(&'static str, &'static Entry)> {
    if typed.is_empty() {
        return None;
    }
    let asked = ["what is the ", "whats the ", "what is ", "whats ", "the "].iter().find_map(|p| typed.strip_prefix(p));
    let fits = |wording: &str| match wording.strip_prefix('?') {
        Some(w) => typed == w || asked == Some(w),
        None => typed == wording,
    };
    EGGS.iter().find_map(|e| {
        let mut readings = e.reading.split('|');
        let first = readings.clone().next()?;
        let reading = readings.find(|r| fits(r)).or_else(|| e.also.split('|').any(fits).then_some(first))?;
        Some((reading, e))
    })
}

/// Without "- ", "* ", "> " or "1. " in front.
fn without_marker(mut line: &str) -> &str {
    loop {
        let numbered = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let rest = if numbered.len() < line.len() {
            numbered.strip_prefix(". ")
        } else {
            ["- ", "* ", "> "].iter().find_map(|m| line.strip_prefix(m))
        };
        match rest {
            Some(rest) => line = rest.trim_start(),
            None => return line,
        }
    }
}

/// Lower case and single spaces, without apostrophes or commas, which people leave out.
fn tidy(line: &str) -> String {
    let mut tidy = String::with_capacity(line.len());
    for word in line.split_whitespace() {
        if !tidy.is_empty() {
            tidy.push(' ');
        }
        tidy.extend(word.chars().filter(|c| !matches!(c, '\'' | '’' | ',')).flat_map(char::to_lowercase));
    }
    tidy
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(line: &str) -> &'static str {
        answer(line).unwrap_or_else(|| panic!("nothing for {line:?}")).answer
    }

    #[test]
    fn starless() {
        for line in
            ["starless", "Starless", "STARLESS", "starless ", "- starless", "1. Starless", "listening to starless"]
        {
            assert_eq!(offer(line), Some("and bible black"), "{line:?}");
            assert_eq!(says(line), "and bible black", "{line:?}");
        }
        for line in ["starles", "astarless", "starless  ", "starless night", "starlessness", "sun-starless", "é"] {
            assert_eq!(offer(line), None, "{line:?}");
        }
        assert_eq!(offer(&format!("{} starless", "long ".repeat(100))), Some("and bible black"));
        assert_eq!(offer("starless and bible black"), None);
    }

    #[test]
    fn must_haves() {
        assert!(says("make me a sandwich").contains("yourself"));
        assert_eq!(says("sudo make me a sandwich"), "Okay.");
        assert!(says("airspeed velocity of an unladen swallow").contains("African or European"));
        let african = says("airspeed velocity of an unladen African swallow");
        let european = says("airspeed velocity of an unladen European swallow");
        assert_ne!(african, european);
        for line in ["vim", "vi", "neovim", "how to exit vim", ":q", ":wq", ":q!", "vim vs nano", "emacs", "nano"] {
            says(line);
        }
        assert_ne!(says(":q"), says(":q!"));
    }

    #[test]
    fn wordings() {
        let swallow = says("airspeed velocity of an unladen swallow");
        for line in [
            "What is the airspeed velocity of an unladen swallow?",
            "what's the airspeed velocity of an unladen swallow",
            "What’s the air speed velocity of an unladen swallow ?",
            "whats the airspeed of an unladen swallow",
            "  -   The  Airspeed velocity of an unladen swallow...  ",
            "> 1. airspeed velocity of an unladen swallow",
        ] {
            assert_eq!(says(line), swallow, "{line:?}");
        }
        assert_eq!(says("* Sudo make me a sandwich!"), "Okay.");
        assert_eq!(says("Don't panic"), says("dont panic."));
        assert_eq!(says("What is the answer to life, the universe, and everything?"), "42");
        assert_eq!(says(":Q!"), says(":q!"));
    }

    #[test]
    fn offers_only_a_few() {
        assert_eq!(offer("sudo make me a sandwich"), Some("Okay."));
        assert_eq!(offer("- :wq "), Some(says(":wq")));
        for line in ["vim", "nano", "hello world", "spam", "make me a sandwich", ":wq  "] {
            assert_eq!(offer(line), None, "{line:?}");
        }
    }

    #[test]
    fn leaves_notes_alone() {
        for line in [
            "",
            " ",
            "-",
            "- ",
            "1. ",
            "?",
            "...",
            "c",
            "e",
            "g",
            "x",
            "y",
            "pi",
            "mole",
            "life",
            "force",
            "time",
            "red",
            "sum",
            "speed",
            "swallow",
            "airspeed",
            "velocity",
            "5 km",
            "5 km in miles",
            "2 + 2",
            "3 * (4 - 1)",
            "1.",
            "42",
            "H2O",
            "Na",
            "Ni",
            "iron",
            "F",
            "F = ma",
            "speed of light",
            "avogadro number",
            "sin(30)",
            "the meaning of the poem",
            "# vim",
            "## Emacs",
            "# The meaning of life",
            "vim is a text editor",
            "we use nano in class",
            "Photosynthesis",
            "the mitochondria make ATP",
            "in the court of law",
            "what is the airspeed of a plane",
            "apt",
            "snap",
            "brew",
            "port",
            "yay",
            "sudo apt update the laptop",
            "the French Revolution",
            "a + b",
            "so",
            "make",
            "man",
            "what is",
            "the",
            "what is the",
            "Macbeth: ",
            "- [ ] homework",
        ] {
            assert_eq!(answer(line), None, "{line:?}");
            assert_eq!(offer(line), None, "{line:?}");
        }
    }

    #[test]
    fn several_readings() {
        for e in EGGS.iter().filter(|e| e.reading.contains('|')) {
            for reading in e.reading.split('|') {
                assert_eq!(answer(reading), Some(Egg { reading, answer: e.answer }));
            }
        }
    }

    #[test]
    fn table_is_sound() {
        let fits = |s: &str| s.chars().all(|c| c == ' ' || c.is_ascii_graphic() || "\n…“”→√∞·•".contains(c));
        let mut seen = std::collections::HashSet::new();
        for e in EGGS {
            let first = e.reading.split('|').next().unwrap();
            assert!(!first.is_empty() && !e.answer.trim().is_empty(), "{}", e.reading);
            assert!(fits(e.answer) && fits(e.reading), "{}", e.reading);
            let mut own = std::collections::HashSet::new();
            for wording in e.reading.split('|').chain(e.also.split('|')).filter(|w| !w.is_empty()) {
                let bare = wording.strip_prefix('?').unwrap_or(wording);
                assert_eq!(tidy(bare), bare, "not tidy: {wording}");
                assert!(bare.len() <= LONGEST, "too long: {wording}");
                assert_eq!(lookup(bare).map(|(_, f)| f.reading), Some(e.reading), "{wording}");
                own.insert(bare);
            }
            for wording in own {
                assert!(seen.insert(wording), "two eggs for {wording}");
            }
        }
        assert!(fits(STARLESS.answer));
    }

    #[test]
    fn odd_input() {
        let long = "vim ".repeat(100_000);
        for line in [
            "🦀",
            "🦀starless",
            "ａstarless",
            "e\u{301}starless",
            "éarless",
            "€€€",
            "'",
            "\"",
            "’",
            "‘’“”",
            "İ",
            "\t\t",
            "- - - ",
            "999999999999999999999. ",
            "\0",
            "vim\u{a0}",
            long.as_str(),
        ] {
            let _ = (answer(line), offer(line));
        }
    }
}
