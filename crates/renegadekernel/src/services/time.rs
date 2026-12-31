// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/time.rs
//   Part of: renegadekernel - Horizon OS, high level: threads, memory, IPC and all services
//
//   This file is part of Renegade, an emulator for the Nintendo Switch that is written in Rust and
//   runs on Windows and Linux. All of the console's system software is recreated at a high level,
//   guest code is compiled while it runs, and all graphics go through WebGPU.
//
//   Renegade is free software: you can redistribute it and/or modify it under the terms of version 3
//   of the GNU Affero General Public License, as published by the Free Software Foundation. If you
//   let others use a changed version, also over a network, you have to offer them its source code
//   under the same license.
//
//   Renegade is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without
//   even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU
//   Affero General Public License for more details: <https://www.gnu.org/licenses/agpl-3.0.html>.
//
//   Renegade does not enable piracy. It contains no games, no keys, no firmware and no code of
//   Nintendo, and it does not decrypt anything. Only use games that you dumped from your own console.
//   Renegade is not affiliated with, or endorsed by, Nintendo. Nintendo Switch is their trademark.
//
//   SPDX-License-Identifier: AGPL-3.0-only
//
// ==================================================================================================

//! `time:u`: clocks and calendar. The time zone is UTC.

use std::time::{SystemTime, UNIX_EPOCH};

use renegadecpu::mem::Shared;

use super::Simple;
use crate::ipc::{Reply, Request, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::{Object, Process};

const DAY: i64 = 86400;

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn uptime() -> i64 {
    (crate::speed::time() / 1_000_000_000) as i64
}

pub fn root(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 | 1 | 4 | 5 => reply.service(Simple { name: "system clock", run: system_clock }),
        2 => reply.service(Simple { name: "steady clock", run: steady_clock }),
        3 => reply.service(Simple { name: "time zone", run: time_zone }),
        20 => {
            let shared = Shared::new(0x1000);
            // Each clock has a counter that picks one of two copies. The steady clock counts from zero at the start,
            // and the system clocks are an offset from it.
            let offset = (now() - uptime()).to_le_bytes();
            for clock in [0x38, 0x80] {
                for copy in 0..2 {
                    shared.write(clock + 8 + copy * 0x20, &offset);
                }
            }
            p.shared.push(shared);
            reply.copy(Object::Shared(p.shared.len() - 1));
        }
        100 | 200 => reply.u8(1),
        101 => {}
        300 => reply.u64((now() - uptime()) as u64),
        400 | 401 => {
            let data = snapshot(request.u32(0) as u8);
            p.mem.write_bytes(request.output(0).0, &data).map_err(|_| result::INVALID_ADDRESS)?;
        }
        // The time between two of them, in nanoseconds.
        500 | 501 => {
            let time = |i: usize| p.mem.read(request.input(i).0 + 0x40).map(i64::from_le_bytes);
            let (Ok(first), Ok(second)) = (time(0), time(1)) else { return Err(result::INVALID_ADDRESS) };
            reply.u64(second.wrapping_sub(first).wrapping_mul(1_000_000_000) as u64);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn system_clock(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => reply.u64(now() as u64),
        2 => {
            reply.u64((now() - uptime()) as u64);
            reply.bytes(&[0; 0x18]);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

fn steady_clock(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => {
            reply.u64(uptime() as u64);
            reply.bytes(&[0; 0x10]);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// Days since 1970 to year, month and day.
fn date(days: i64) -> (i64, i64, i64) {
    // Counting from March puts the leap day at the end of the year.
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + (month <= 2) as i64, month, day)
}

fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = year - (month <= 2) as i64;
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

/// Date and time, and then the day of the week and of the year and the name of the time zone.
fn calendar(time: i64) -> Vec<u8> {
    let (day, second) = (time.div_euclid(DAY), time.rem_euclid(DAY));
    let (year, month, date) = date(day);
    let mut out = (year as u16).to_le_bytes().to_vec();
    out.extend([month, date, second / 3600, second / 60 % 60, second % 60, 0].map(|v| v as u8));
    out.extend_from_slice(&((day + 4).rem_euclid(7) as u32).to_le_bytes());
    out.extend_from_slice(&((day - days(year, 1, 1)) as u32).to_le_bytes());
    out.extend_from_slice(b"UTC\0\0\0\0\0");
    // No daylight saving, and no difference to UTC.
    out.extend_from_slice(&[0; 8]);
    out
}

/// All clocks at one time.
fn snapshot(kind: u8) -> Vec<u8> {
    const CALENDAR: usize = 8;
    let time = now();
    let mut context = (time - uptime()).to_le_bytes().to_vec();
    context.extend_from_slice(&[0; 0x18]);
    let date = calendar(time);
    let mut out = [&context[..], &context].concat();
    out.extend_from_slice(&[time.to_le_bytes(), time.to_le_bytes()].concat());
    for part in [&date[..CALENDAR], &date[..CALENDAR], &date[CALENDAR..], &date[CALENDAR..]] {
        out.extend_from_slice(part);
    }
    out.extend_from_slice(&uptime().to_le_bytes());
    out.extend_from_slice(&[0; 0x10]);
    let mut zone = [0; 0x24];
    zone[..3].copy_from_slice(b"UTC");
    out.extend_from_slice(&zone);
    out.extend_from_slice(&[1, kind, 0, 0]);
    out
}

fn time_zone(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => {
            let mut name = [0; 0x24];
            name[..3].copy_from_slice(b"UTC");
            reply.bytes(&name);
        }
        2 => reply.u32(1),
        // An empty rule stands for UTC.
        4 => {
            let (at, size) = request.output(0);
            p.mem.write_bytes(at, &vec![0; size.min(0x4000) as usize]).map_err(|_| result::INVALID_ADDRESS)?;
        }
        100 | 101 => {
            reply.bytes(&calendar(request.u64(0) as i64));
        }
        201 | 202 => {
            let date = request.u64(0).to_le_bytes();
            let year = u16::from_le_bytes([date[0], date[1]]) as i64;
            let [month, day, hour, minute, second] = [2, 3, 4, 5, 6].map(|i| date[i] as i64);
            let time = days(year, month, day) * DAY + hour * 3600 + minute * 60 + second;
            p.mem.write_bytes(request.output(0).0, &time.to_le_bytes()).map_err(|_| result::INVALID_ADDRESS)?;
            reply.u32(1);
        }
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_have_their_size() {
        assert_eq!(snapshot(0).len(), 0xd0);
    }

    #[test]
    fn dates() {
        for (day, expected) in [(0, (1970, 1, 1)), (11_016, (2000, 2, 29)), (20_816, (2026, 12, 29)), (-1, (1969, 12, 31))] {
            assert_eq!(date(day), expected);
            assert_eq!(days(expected.0, expected.1, expected.2), day);
        }
    }
}
