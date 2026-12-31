//! The laptop itself: battery, screen brightness, Wi-Fi and power.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Default)]
pub struct Battery {
    pub percent: u8,
    /// Plugged in, whether or not it is full.
    pub charging: bool,
    /// What the whole laptop is using. Only known while running on the battery.
    pub watts: Option<f64>,
    /// The same over the last few minutes, so that one busy moment doesn't change much.
    pub usual_watts: Option<f64>,
    /// The energy left in it, in watt-hours.
    pub energy: Option<f64>,
}

impl Battery {
    /// About how long it will last if things carry on like this, such as "2h 30m".
    pub fn time_left(&self) -> Option<String> {
        let minutes = self.energy? / self.usual_watts? * 60.0;
        // Anything longer is a battery that isn't telling the truth.
        if !(0.0..100.0 * 60.0).contains(&minutes) {
            return None;
        }
        // It's only a guess, so don't make it look exact.
        let minutes = if minutes < 60.0 { minutes as u32 } else { (minutes / 5.0).round() as u32 * 5 };
        Some(if minutes < 60 { format!("{minutes}m") } else { format!("{}h {:02}m", minutes / 60, minutes % 60) })
    }
}

fn read(path: PathBuf) -> Option<String> {
    Some(fs::read_to_string(path).ok()?.trim().to_owned())
}

fn first_in(dir: &str, matches: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| matches(p))
}

/// Read the battery. `last` is what it said a minute ago.
pub fn battery(last: Option<&Battery>) -> Option<Battery> {
    battery_in("/sys/class/power_supply", last)
}

fn battery_in(supplies: &str, last: Option<&Battery>) -> Option<Battery> {
    let dir = first_in(supplies, |p| {
        // Wireless mice and the like are listed too, with the scope "Device".
        read(p.join("type")).is_some_and(|t| t == "Battery")
            && read(p.join("scope")).is_none_or(|s| s != "Device")
    })?;
    let number = |f: &str| read(dir.join(f))?.parse::<f64>().ok();
    let charging = read(dir.join("status")).is_some_and(|s| s != "Discharging");
    // Batteries report either power (in millionths of a watt) or current and voltage.
    let watts = number("power_now")
        .map(|p| p / 1e6)
        .or_else(|| Some(number("current_now")? * number("voltage_now")? / 1e12))
        .map(f64::abs)
        .filter(|w| !charging && *w > 0.0);
    let usual_watts = watts.map(|now| match last.and_then(|b| b.usual_watts) {
        Some(before) => 0.7 * before + 0.3 * now,
        None => now,
    });
    let energy = number("energy_now")
        .map(|e| e / 1e6)
        .or_else(|| Some(number("charge_now")? * number("voltage_now")? / 1e12));
    Some(Battery { percent: number("capacity")? as u8, charging, watts, usual_watts, energy })
}

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|_| format!("{program} isn't installed"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

/// The next brightness level, about a tenth of the range away and never fully off.
fn step(now: u32, max: u32, up: bool) -> u32 {
    let step = (max / 10).max(1);
    let lowest = (max / 50).max(1);
    if up {
        // From the dimmest level, go to a whole step rather than just past it.
        if now < step { step } else { (now + step).min(max) }
    } else {
        now.saturating_sub(step).max(lowest)
    }
}

/// Change the brightness. logind allows this for whoever is logged in, without root.
pub fn brightness(up: bool) -> Result<String, String> {
    let dir = first_in("/sys/class/backlight", |_| true).ok_or("This screen has no brightness control")?;
    let get = |f: &str| read(dir.join(f)).and_then(|v| v.parse::<u32>().ok());
    let (Some(now), Some(max)) = (get("brightness"), get("max_brightness")) else {
        return Err("Couldn't read the brightness".into());
    };
    let new = step(now, max, up);
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    run(
        "busctl",
        &[
            "call",
            "org.freedesktop.login1",
            "/org/freedesktop/login1/session/auto",
            "org.freedesktop.login1.Session",
            "SetBrightness",
            "ssu",
            "backlight",
            &name,
            &new.to_string(),
        ],
    )?;
    Ok(format!("Brightness {}%", (new * 100).div_ceil(max)))
}

/// Turn Wi-Fi off if it is on, and on if it is off.
pub fn toggle_wifi() -> Result<String, String> {
    let on = run("nmcli", &["radio", "wifi"])? == "enabled";
    run("nmcli", &["radio", "wifi", if on { "off" } else { "on" }])?;
    Ok(if on { "Wi-Fi off" } else { "Wi-Fi on" }.into())
}

pub fn suspend() -> Result<String, String> {
    run("systemctl", &["suspend"]).map(|_| String::new())
}

pub fn power_off() -> Result<String, String> {
    run("systemctl", &["poweroff"]).map(|_| String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batteries() {
        type Files<'a> = &'a [(&'a str, &'a str)];
        let read_from = |files: Files| {
            let dir = tempfile::tempdir().unwrap();
            for (path, text) in files {
                let path = dir.path().join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, format!("{text}\n")).unwrap();
            }
            battery_in(dir.path().to_str().unwrap(), None).map(|b| (b.percent, b.charging, b.watts))
        };
        let base = [("BAT0/type", "Battery"), ("BAT0/capacity", "83"), ("BAT0/status", "Discharging")];
        let with = |more: Files| read_from(&[&base[..], more].concat());
        assert_eq!(with(&[]), Some((83, false, None)));
        assert_eq!(with(&[("BAT0/power_now", "4210000")]), Some((83, false, Some(4.21))));
        // Some report a negative current while discharging.
        let current = [("BAT0/current_now", "-500000"), ("BAT0/voltage_now", "12000000")];
        assert_eq!(with(&current), Some((83, false, Some(6.0))));
        // While charging, the same number is the charging speed instead.
        let plugged = [("BAT0/status", "Charging"), ("BAT0/power_now", "30000000")];
        assert_eq!(with(&plugged), Some((83, true, None)));
        assert_eq!(with(&[("BAT0/power_now", "0")]), Some((83, false, None)));
        let mouse = [("m/type", "Battery"), ("m/scope", "Device"), ("m/capacity", "50"), ("AC/type", "Mains")];
        assert_eq!(read_from(&mouse), None);
        assert_eq!(read_from(&[]), None);
    }

    #[test]
    fn how_long_the_battery_lasts() {
        let dir = tempfile::tempdir().unwrap();
        let bat = dir.path().join("BAT0");
        fs::create_dir(&bat).unwrap();
        let mut last = None;
        let mut after = |files: &[(&str, &str)]| {
            for (name, text) in files {
                fs::write(bat.join(name), text).unwrap();
            }
            last = battery_in(dir.path().to_str().unwrap(), last.as_ref());
            last.as_ref().unwrap().time_left()
        };
        // What the laptop nw is for really says.
        let real = [("type", "Battery"), ("status", "Discharging"), ("capacity", "42"), ("energy_now", "15058000"), ("power_now", "6013000")];
        assert_eq!(after(&real).unwrap(), "2h 30m");
        // A busy minute counts, but not for everything.
        assert_eq!(after(&[("power_now", "30000000")]).unwrap(), "1h 10m");
        assert_eq!(after(&[("status", "Charging")]), None);
        // Being plugged in starts it again.
        assert_eq!(after(&[("status", "Discharging"), ("power_now", "20000000")]).unwrap(), "45m");
        assert_eq!(after(&[("energy_now", "0")]).unwrap(), "0m");
        fs::remove_file(bat.join("energy_now")).unwrap();
        assert_eq!(after(&[]), None);
        // Some count charge instead.
        assert_eq!(after(&[("charge_now", "5000000"), ("voltage_now", "12000000")]).unwrap(), "3h 00m");
        let odd = Battery { percent: 50, usual_watts: Some(0.001), energy: Some(40.0), ..Battery::default() };
        assert_eq!(odd.time_left(), None);
    }

    #[test]
    fn brightness_steps_stay_in_range() {
        let mut b = 1000;
        for _ in 0..20 {
            b = step(b, 1000, false);
        }
        assert_eq!(b, 20);
        for _ in 0..20 {
            b = step(b, 1000, true);
        }
        assert_eq!(b, 1000);
        // Some screens only have a handful of levels.
        assert_eq!(step(1, 7, false), 1);
        assert_eq!(step(1, 7, true), 2);
        assert_eq!(step(7, 7, true), 7);
    }
}
