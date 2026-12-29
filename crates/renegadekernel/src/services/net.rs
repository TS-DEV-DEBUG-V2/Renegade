// ==================================================================================================
//
//   Renegade Switch Emulator © 2026 TS-DEV-DEBUG-V2
//   License: AGPL-v3.0
//
//   File:    crates/renegadekernel/src/services/net.rs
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

//! The network: sockets, which are those of the host, names, and what is known about the connection.

use std::collections::HashMap;
use std::io;
use std::mem::MaybeUninit;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, ToSocketAddrs, UdpSocket};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, SockAddr, Socket, Type};

use super::Simple;
use crate::ipc::{Buffer, Reply, Request, Service, UNKNOWN_COMMAND};
use crate::svc::result;
use crate::Process;

/// How much of the network programs can use.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Access {
    /// The console is offline.
    #[default]
    Off,
    /// Programs can connect to others, but only this computer can connect to them.
    Local,
    /// Others can connect to programs as well.
    Open,
}

#[derive(Default)]
pub struct Net {
    pub access: Access,
    sockets: Vec<Option<Open>>,
    /// Calls that wait, by thread.
    pending: HashMap<usize, Pending>,
    lookups: HashMap<usize, Receiver<Option<Vec<Ipv4Addr>>>>,
}

struct Open {
    socket: Socket,
    stream: bool,
    /// What the guest wants. To the host no socket ever blocks.
    blocking: bool,
    connecting: bool,
    bound: bool,
    receive_timeout: Option<Duration>,
    send_timeout: Option<Duration>,
}

#[derive(Clone, Copy)]
struct Pending {
    since: Instant,
    /// Bytes that are already transferred.
    done: usize,
}

enum Fail {
    /// As in Linux, which is what the system uses.
    Errno(u32),
    /// The thread has to call again later.
    Wait,
}

type Outcome<T> = Result<T, Fail>;

/// The first descriptors usually mean something else.
const FIRST: usize = 3;
const MOST_SOCKETS: usize = 256;
const MAX_TRANSFER: usize = 1 << 20;
const FAMILY: u8 = 2;
const ADDRESS_SIZE: usize = 16;

const EBADF: u32 = 9;
const EAGAIN: u32 = 11;
const EFAULT: u32 = 14;
const EINVAL: u32 = 22;
const EMFILE: u32 = 24;
const ENOTTY: u32 = 25;
const EPROTONOSUPPORT: u32 = 93;
const EOPNOTSUPP: u32 = 95;
const EAFNOSUPPORT: u32 = 97;
const ENETDOWN: u32 = 100;
const EISCONN: u32 = 106;
const EALREADY: u32 = 114;
const EINPROGRESS: u32 = 115;

const PEEK: u32 = 2;
const WAIT_ALL: u32 = 0x40;
const DO_NOT_WAIT: u32 = 0x80;

const CAN_READ: u16 = 1;
const CAN_WRITE: u16 = 4;
const HAS_ERROR: u16 = 8;
const HUNG_UP: u16 = 0x10;
const INVALID: u16 = 0x20;
const CAN_READ_NORMAL: u16 = 0x40;

fn errno(error: &io::Error) -> u32 {
    use io::ErrorKind::*;
    match error.kind() {
        WouldBlock => EAGAIN,
        PermissionDenied => 13,
        BrokenPipe => 32,
        AddrInUse => 98,
        AddrNotAvailable => 99,
        NetworkDown => ENETDOWN,
        NetworkUnreachable => 101,
        ConnectionAborted => 103,
        ConnectionReset => 104,
        NotConnected => 107,
        TimedOut => 110,
        ConnectionRefused => 111,
        HostUnreachable => 113,
        _ => EINVAL,
    }
}

impl From<io::Error> for Fail {
    fn from(error: io::Error) -> Fail {
        Fail::Errno(errno(&error))
    }
}

fn is_in_progress(error: &io::Error) -> bool {
    // Linux and macOS have a number of their own for it.
    error.kind() == io::ErrorKind::WouldBlock || cfg!(unix) && matches!(error.raw_os_error(), Some(115 | 36))
}

fn parse_address(bytes: &[u8]) -> Outcome<SocketAddrV4> {
    if bytes.len() < 8 {
        return Err(Fail::Errno(EINVAL));
    }
    if bytes[1] != FAMILY {
        return Err(Fail::Errno(EAFNOSUPPORT));
    }
    let ip: [u8; 4] = bytes[4..8].try_into().unwrap();
    Ok(SocketAddrV4::new(ip.into(), u16::from_be_bytes([bytes[2], bytes[3]])))
}

fn address_bytes(address: Option<SocketAddr>) -> [u8; ADDRESS_SIZE] {
    let mut out = [0; ADDRESS_SIZE];
    (out[0], out[1]) = (ADDRESS_SIZE as u8, FAMILY);
    if let Some(SocketAddr::V4(address)) = address {
        out[2..4].copy_from_slice(&address.port().to_be_bytes());
        out[4..8].copy_from_slice(&address.ip().octets());
    }
    out
}

fn input(p: &Process, (at, size): Buffer) -> Outcome<Vec<u8>> {
    let mut data = vec![0; size.min(MAX_TRANSFER as u64) as usize];
    p.mem.read_bytes(at, &mut data).map_err(|_| Fail::Errno(EFAULT))?;
    Ok(data)
}

/// Writes as much as fits.
fn output(p: &mut Process, (at, size): Buffer, data: &[u8]) -> Outcome<()> {
    p.mem.write_bytes(at, &data[..data.len().min(size as usize)]).map_err(|_| Fail::Errno(EFAULT))
}

/// What of `wanted` is true for a socket now, and errors.
fn state(socket: &Socket, wanted: u16) -> u16 {
    let read = wanted & (CAN_READ | CAN_READ_NORMAL);
    let found = host::poll(socket, read != 0, wanted & CAN_WRITE != 0);
    let bit = |is: bool, bits: u16| if is { bits } else { 0 };
    bit(found.read, read) | bit(found.write, wanted & CAN_WRITE) | bit(found.error, HAS_ERROR) | bit(found.closed, HUNG_UP)
}

/// The address of this computer in its network, if it has one. This sends nothing.
fn own_address() -> Option<Ipv4Addr> {
    const ANYWHERE: (Ipv4Addr, u16) = (Ipv4Addr::new(192, 0, 2, 1), 9);
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(ANYWHERE).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) => Some(ip),
        IpAddr::V6(_) => None,
    }
}

impl Net {
    fn open(&mut self, fd: u32) -> Outcome<&mut Open> {
        let slot = (fd as usize).checked_sub(FIRST).and_then(|i| self.sockets.get_mut(i));
        slot.and_then(|s| s.as_mut()).ok_or(Fail::Errno(EBADF))
    }

    fn add(&mut self, open: Open) -> Outcome<i32> {
        let free = self.sockets.iter().position(|s| s.is_none()).unwrap_or(self.sockets.len());
        if free == MOST_SOCKETS {
            return Err(Fail::Errno(EMFILE));
        }
        if free == self.sockets.len() {
            self.sockets.push(None);
        }
        open.socket.set_nonblocking(true)?;
        self.sockets[free] = Some(open);
        Ok((free + FIRST) as i32)
    }

    fn new_socket(&mut self, family: u32, kind: u32) -> Outcome<i32> {
        const NOT_BLOCKING: u32 = 0x2000_0000;
        if family != FAMILY as u32 {
            return Err(Fail::Errno(EAFNOSUPPORT));
        }
        let (host, protocol) = match kind & 15 {
            1 => (Type::STREAM, Protocol::TCP),
            2 => (Type::DGRAM, Protocol::UDP),
            _ => return Err(Fail::Errno(EPROTONOSUPPORT)),
        };
        self.add(Open {
            socket: Socket::new(Domain::IPV4, host, Some(protocol))?,
            stream: kind & 15 == 1,
            blocking: kind & NOT_BLOCKING == 0,
            connecting: false,
            bound: false,
            receive_timeout: None,
            send_timeout: None,
        })
    }

    fn bind(&mut self, fd: u32, mut address: SocketAddrV4) -> Outcome<i32> {
        let access = self.access;
        let open = self.open(fd)?;
        // Sockets that only send may use any address.
        if access != Access::Open && (open.stream || address.port() != 0) {
            address.set_ip(Ipv4Addr::LOCALHOST);
        }
        open.socket.bind(&address.into())?;
        open.bound = true;
        Ok(0)
    }

    fn listen(&mut self, fd: u32, backlog: i32) -> Outcome<i32> {
        if !self.open(fd)?.bound {
            self.bind(fd, SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))?;
        }
        let open = self.open(fd)?;
        open.socket.listen(backlog.clamp(1, 128))?;
        if let Some(address) = open.socket.local_addr()?.as_socket() {
            renegadelog::info!(Network, "Listening on {address}");
        }
        Ok(0)
    }

    fn accept(&mut self, fd: u32) -> Outcome<(i32, [u8; ADDRESS_SIZE])> {
        let open = self.open(fd)?;
        match open.socket.accept() {
            Ok((socket, from)) => {
                let from = from.as_socket();
                if let Some(from) = from {
                    renegadelog::info!(Network, "Connection from {from}");
                }
                let fd = self.add(Open {
                    socket,
                    stream: true,
                    blocking: true,
                    connecting: false,
                    bound: true,
                    receive_timeout: None,
                    send_timeout: None,
                })?;
                Ok((fd, address_bytes(from)))
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && open.blocking => Err(Fail::Wait),
            Err(e) => Err(e.into()),
        }
    }

    fn connect(&mut self, fd: u32, address: SocketAddrV4) -> Outcome<i32> {
        let open = self.open(fd)?;
        if open.connecting {
            if state(&open.socket, CAN_WRITE) == 0 {
                return Err(if open.blocking { Fail::Wait } else { Fail::Errno(EALREADY) });
            }
            open.connecting = false;
            return match open.socket.take_error()? {
                Some(error) => Err(error.into()),
                None if open.blocking => Ok(0),
                None => Err(Fail::Errno(EISCONN)),
            };
        }
        if open.stream {
            renegadelog::info!(Network, "Connecting to {address}");
        }
        match open.socket.connect(&address.into()) {
            Ok(()) => Ok(0),
            Err(e) if is_in_progress(&e) => {
                open.connecting = true;
                Err(if open.blocking { Fail::Wait } else { Fail::Errno(EINPROGRESS) })
            }
            Err(e) => Err(e.into()),
        }
    }

    /// What a transfer does that would block: wait, or fail if it does not want to or has waited long enough.
    fn blocked(open: &Open, flags: u32, timeout: Option<Duration>, since: Instant) -> Fail {
        let over = timeout.is_some_and(|t| since.elapsed() >= t);
        if open.blocking && flags & DO_NOT_WAIT == 0 && !over { Fail::Wait } else { Fail::Errno(EAGAIN) }
    }

    /// Receives up to `size` bytes. The data goes after what earlier attempts of the same call have received.
    fn receive(&mut self, fd: u32, size: usize, flags: u32, pending: &mut Pending) -> Outcome<(Vec<u8>, SocketAddrBytes)> {
        /// Windows says this when a datagram is longer than the space for it, which has been filled.
        const CUT_SHORT: i32 = 10040;
        let open = self.open(fd)?;
        let wanted = size.min(MAX_TRANSFER) - pending.done;
        let mut data: Vec<u8> = Vec::with_capacity(wanted);
        let space: &mut [MaybeUninit<u8>] = &mut data.spare_capacity_mut()[..wanted];
        let (space_size, host_flags) = (space.len(), if flags & PEEK != 0 { host::PEEK } else { 0 });
        let received = if open.stream {
            open.socket.recv_with_flags(space, host_flags).map(|n| (n, None))
        } else {
            open.socket.recv_from_with_flags(space, host_flags).map(|(n, from)| (n, from.as_socket()))
        };
        let (count, from) = match received {
            Ok(received) => received,
            Err(e) if cfg!(windows) && e.raw_os_error() == Some(CUT_SHORT) => (space_size, None),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                return Err(Net::blocked(open, flags, open.receive_timeout, pending.since));
            }
            Err(e) => return Err(e.into()),
        };
        // SAFETY: the host has written this many bytes, which are not more than there is space for.
        unsafe { data.set_len(count.min(space_size)) };
        Ok((data, address_bytes(from)))
    }

    fn send(&mut self, fd: u32, data: &[u8], flags: u32, to: Option<SocketAddrV4>, pending: &mut Pending) -> Outcome<i32> {
        let open = self.open(fd)?;
        loop {
            let rest = &data[pending.done.min(data.len())..];
            let sent = match to.filter(|_| !open.stream) {
                Some(to) => open.socket.send_to(rest, &to.into()),
                None => open.socket.send(rest),
            };
            match sent {
                Ok(count) => {
                    pending.done += count;
                    // Threads that can wait send everything.
                    if !open.stream || !open.blocking || pending.done >= data.len() {
                        return Ok(pending.done as i32);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let fail = Net::blocked(open, flags, open.send_timeout, pending.since);
                    return if pending.done > 0 && !matches!(fail, Fail::Wait) { Ok(pending.done as i32) } else { Err(fail) };
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    fn set_option(&mut self, fd: u32, level: u32, name: u32, value: &[u8]) -> Outcome<i32> {
        let word = |i: usize| value.get(i * 4..i * 4 + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()));
        let long = |i: usize| word(i * 2) as u64 | (word(i * 2 + 1) as u64) << 32;
        let time = || {
            let time = Duration::from_secs(long(0)).saturating_add(Duration::from_micros(long(1)));
            (!time.is_zero()).then_some(time)
        };
        let ip = |i: usize| Ipv4Addr::from(word(i).to_le_bytes());
        let open = self.open(fd)?;
        let socket = &open.socket;
        match (level, name) {
            // Windows always lets a port be used again, and means something dangerous by this.
            (0xffff, 0x4) if cfg!(unix) => socket.set_reuse_address(word(0) != 0)?,
            (0xffff, 0x8) => socket.set_keepalive(word(0) != 0)?,
            (0xffff, 0x20) => socket.set_broadcast(word(0) != 0)?,
            (0xffff, 0x80) => socket.set_linger((word(0) != 0).then(|| Duration::from_secs(word(1) as u64)))?,
            (0xffff, 0x1001) => socket.set_send_buffer_size(word(0) as usize)?,
            (0xffff, 0x1002) => socket.set_recv_buffer_size(word(0) as usize)?,
            (0xffff, 0x1005) => open.send_timeout = time(),
            (0xffff, 0x1006) => open.receive_timeout = time(),
            (6, 1) => socket.set_tcp_nodelay(word(0) != 0)?,
            (0, 10) => socket.set_multicast_ttl_v4(value.first().copied().unwrap_or(1) as u32)?,
            (0, 11) => socket.set_multicast_loop_v4(value.first().is_some_and(|&v| v != 0))?,
            (0, 12) => socket.join_multicast_v4(&ip(0), &ip(1))?,
            (0, 13) => socket.leave_multicast_v4(&ip(0), &ip(1))?,
            // These only make things faster or slower.
            _ => renegadelog::once!(Debug, Network, "Socket option {name:#x} of level {level:#x} changes nothing"),
        }
        Ok(0)
    }

    fn option(&mut self, fd: u32, level: u32, name: u32) -> Outcome<u32> {
        let open = self.open(fd)?;
        Ok(match (level, name) {
            (0xffff, 0x1001) => open.socket.send_buffer_size()? as u32,
            (0xffff, 0x1002) => open.socket.recv_buffer_size()? as u32,
            (0xffff, 0x1007) => open.socket.take_error()?.map_or(0, |e| errno(&e)),
            (0xffff, 0x1008) => if open.stream { 1 } else { 2 },
            (6, 1) => open.socket.tcp_nodelay()? as u32,
            _ => 0,
        })
    }

    /// The state of a descriptor. Those that are not open are reported as such.
    fn poll(&mut self, fd: u32, wanted: u16) -> u16 {
        match self.open(fd) {
            Ok(open) => state(&open.socket, wanted),
            Err(_) => INVALID,
        }
    }
}

type SocketAddrBytes = [u8; ADDRESS_SIZE];

pub fn sockets(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        0 => {
            reply.u64(0);
            return Ok(());
        }
        1 => return Ok(()),
        2..=31 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    let thread = p.current;
    let mut pending =
        p.system.net.pending.remove(&thread).unwrap_or(Pending { since: Instant::now(), done: 0 });
    let mut more = Vec::new();
    let outcome = if p.system.net.access == Access::Off {
        renegadelog::once!(Warning, Network, "The program wants the network, which is off. --network local turns it on");
        Err(Fail::Errno(ENETDOWN))
    } else {
        call(p, request, &mut pending, &mut more)
    };
    // Every call returns a value and an errno.
    match outcome {
        Ok(value) => {
            reply.u32(value as u32);
            reply.u32(0);
            more.iter().for_each(|&v| reply.u32(v));
        }
        Err(Fail::Errno(errno)) => {
            reply.u32(u32::MAX);
            reply.u32(errno);
            reply.u32(0);
        }
        Err(Fail::Wait) => {
            p.system.net.pending.insert(thread, pending);
            p.retry = true;
        }
    }
    Ok(())
}

fn call(p: &mut Process, request: &Request, pending: &mut Pending, more: &mut Vec<u32>) -> Outcome<i32> {
    let (a, b, c) = (request.u32(0), request.u32(4), request.u32(8));
    let (first_in, first_out) = (request.input_at(0), request.output_at(0));
    let mut give_address = |p: &mut Process, to: Buffer, address: SocketAddrBytes| {
        more.push(ADDRESS_SIZE as u32);
        output(p, to, &address)
    };
    match request.command {
        2 | 3 => p.system.net.new_socket(a, b),
        5 => select(p, request, pending),
        6 => {
            const SIZE: usize = 8;
            let mut list = input(p, first_in)?;
            list.truncate(a as usize * SIZE);
            let mut ready = 0;
            for entry in list.chunks_exact_mut(SIZE) {
                let fd = i32::from_le_bytes(entry[..4].try_into().unwrap());
                let wanted = u16::from_le_bytes([entry[4], entry[5]]);
                let found = u32::try_from(fd).map_or(0, |fd| p.system.net.poll(fd, wanted));
                entry[6..8].copy_from_slice(&found.to_le_bytes());
                ready += (found != 0) as i32;
            }
            let timeout = u64::try_from(b as i32).ok().map(Duration::from_millis);
            if ready == 0 && timeout.is_none_or(|t| pending.since.elapsed() < t) {
                return Err(Fail::Wait);
            }
            output(p, first_out, &list)?;
            Ok(ready)
        }
        8 | 9 | 25 => {
            let flags = if request.command == 25 { 0 } else { b };
            let size = first_out.1 as usize;
            loop {
                let (data, from) = match p.system.net.receive(a, size, flags, pending) {
                    Err(Fail::Errno(_)) if pending.done > 0 => return Ok(pending.done as i32),
                    received => received?,
                };
                output(p, (first_out.0 + pending.done as u64, first_out.1 - pending.done as u64), &data)?;
                if request.command == 9 {
                    give_address(p, request.output_at(1), from)?;
                }
                pending.done += data.len();
                let whole = flags & WAIT_ALL == 0 || flags & PEEK != 0 || pending.done >= size.min(MAX_TRANSFER);
                if whole || data.is_empty() || request.command == 9 {
                    return Ok(pending.done as i32);
                }
            }
        }
        10 | 11 | 24 => {
            let data = input(p, first_in)?;
            let to = request.input_at(1);
            let to = if request.command == 11 && to.1 != 0 { Some(parse_address(&input(p, to)?)?) } else { None };
            p.system.net.send(a, &data, if request.command == 24 { 0 } else { b }, to, pending)
        }
        12 => {
            let (fd, from) = p.system.net.accept(a)?;
            give_address(p, first_out, from)?;
            Ok(fd)
        }
        13 => {
            let address = parse_address(&input(p, first_in)?)?;
            p.system.net.bind(a, address)
        }
        14 => {
            let address = parse_address(&input(p, first_in)?)?;
            p.system.net.connect(a, address)
        }
        15 => {
            let address = p.system.net.open(a)?.socket.peer_addr()?;
            give_address(p, first_out, address_bytes(address.as_socket()))?;
            Ok(0)
        }
        16 => {
            // Windows has no address for sockets that were never used.
            let address = p.system.net.open(a)?.socket.local_addr().ok().and_then(|a: SockAddr| a.as_socket());
            give_address(p, first_out, address_bytes(address))?;
            Ok(0)
        }
        17 => {
            let value = p.system.net.option(a, b, c)?;
            output(p, first_out, &value.to_le_bytes())?;
            more.push(4);
            Ok(0)
        }
        18 => p.system.net.listen(a, b as i32),
        19 => {
            const NOT_BLOCKING: u32 = 0x8004_667e;
            if b != NOT_BLOCKING {
                return Err(Fail::Errno(ENOTTY));
            }
            let value = input(p, first_in)?;
            p.system.net.open(a)?.blocking = value.iter().all(|&v| v == 0);
            Ok(0)
        }
        20 => {
            const NOT_BLOCKING: u32 = 0x800;
            let open = p.system.net.open(a)?;
            match b {
                3 => return Ok(if open.blocking { 0 } else { NOT_BLOCKING as i32 }),
                4 => open.blocking = c & NOT_BLOCKING == 0,
                _ => return Err(Fail::Errno(EINVAL)),
            }
            Ok(0)
        }
        21 => {
            let value = input(p, first_in)?;
            p.system.net.set_option(a, b, c, &value)
        }
        22 => {
            use std::net::Shutdown::*;
            let how = [Read, Write, Both].get(b as usize).copied().ok_or(Fail::Errno(EINVAL))?;
            p.system.net.open(a)?.socket.shutdown(how)?;
            Ok(0)
        }
        26 => {
            p.system.net.open(a)?;
            p.system.net.sockets[a as usize - FIRST] = None;
            Ok(0)
        }
        27 => {
            let open = p.system.net.open(a)?;
            let copy = Open { socket: open.socket.try_clone()?, ..*open };
            p.system.net.add(copy)
        }
        _ => Err(Fail::Errno(EOPNOTSUPP)),
    }
}

/// The older way to wait for several descriptors, with a set of bits for each thing that can happen.
fn select(p: &mut Process, request: &Request, pending: &Pending) -> Outcome<i32> {
    const MOST: u32 = 1024;
    let count = request.u32(0).min(MOST);
    let sets = [0, 1, 2].map(|i| input(p, request.input_at(i)));
    let [read, write, except] = sets;
    let (mut ready, mut found) = (0, [read?, write?, except?]);
    for (set, wanted) in found.iter_mut().zip([CAN_READ, CAN_WRITE, 0]) {
        for fd in 0..count.min(set.len() as u32 * 8) {
            let (byte, bit) = (fd as usize / 8, 1 << (fd % 8));
            if set[byte] & bit == 0 {
                continue;
            }
            let state = p.system.net.poll(fd, wanted);
            if state & INVALID != 0 {
                return Err(Fail::Errno(EBADF));
            }
            if state == 0 || wanted == 0 && state & HAS_ERROR == 0 {
                set[byte] &= !bit;
            } else {
                ready += 1;
            }
        }
    }
    let timeout = Duration::from_secs(request.u64(8)).saturating_add(Duration::from_micros(request.u64(16)));
    let endless = request.u32(24) & 0xff != 0;
    if ready == 0 && (endless || pending.since.elapsed() < timeout) {
        return Err(Fail::Wait);
    }
    for (i, set) in found.iter().enumerate() {
        output(p, request.output_at(i), set)?;
    }
    Ok(ready)
}

// Names.

const NAME_NOT_KNOWN: u32 = 8;
const SERVICE_NOT_KNOWN: u32 = 9;
const PASSIVE: u32 = 1;
const ONLY_NUMBERS: u32 = 4;

fn text(p: &Process, buffer: Buffer) -> Result<String, u32> {
    const LONGEST: u64 = 0x400;
    let mut bytes = vec![0; buffer.1.min(LONGEST) as usize];
    p.mem.read_bytes(buffer.0, &mut bytes).map_err(|_| result::INVALID_ADDRESS)?;
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    Ok(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// The addresses of a name, which are none if nobody knows it. `None` if the thread has to ask again.
fn look_up(p: &mut Process, name: &str) -> Option<Vec<Ipv4Addr>> {
    if let Ok(address) = name.parse() {
        return Some(vec![address]);
    }
    let thread = p.current;
    if p.system.net.access == Access::Off {
        return Some(Vec::new());
    }
    let answer = p.system.net.lookups.entry(thread).or_insert_with(|| {
        renegadelog::info!(Network, "Looking up \"{name}\"");
        // The host can take seconds for this, and the other threads go on.
        let (to, from) = mpsc::channel();
        let name = name.to_string();
        std::thread::spawn(move || {
            let found = (name.as_str(), 0).to_socket_addrs().ok().map(|list| {
                let v4 = |a: SocketAddr| if let IpAddr::V4(ip) = a.ip() { Some(ip) } else { None };
                list.filter_map(v4).collect()
            });
            // Nobody listens any more if the program has ended.
            let _ = to.send(found);
        });
        from
    });
    match answer.try_recv() {
        Err(TryRecvError::Empty) => {
            p.retry = true;
            None
        }
        answer => {
            p.system.net.lookups.remove(&thread);
            Some(answer.ok().flatten().unwrap_or_default())
        }
    }
}

/// Everything is big-endian, even what was so already.
fn host_entry(name: &str, addresses: &[Ipv4Addr]) -> Vec<u8> {
    let mut out = [name.as_bytes(), &[0]].concat();
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(&(FAMILY as u16).to_be_bytes());
    out.extend_from_slice(&4u16.to_be_bytes());
    out.extend_from_slice(&(addresses.len() as u32).to_be_bytes());
    addresses.iter().for_each(|a| out.extend(a.octets().iter().rev()));
    out
}

fn address_list(addresses: &[Ipv4Addr], port: u16, kinds: &[(u32, u32)]) -> Vec<u8> {
    const MAGIC: u32 = 0xbeef_cafe;
    let mut out = Vec::new();
    for address in addresses {
        for &(kind, protocol) in kinds {
            for v in [MAGIC, 0, FAMILY as u32, kind, protocol, ADDRESS_SIZE as u32] {
                out.extend_from_slice(&v.to_be_bytes());
            }
            out.extend_from_slice(&[ADDRESS_SIZE as u8, FAMILY]);
            out.extend_from_slice(&port.to_le_bytes());
            out.extend(address.octets().iter().rev());
            // Unused, and no other name.
            out.extend_from_slice(&[0; 9]);
        }
    }
    out.extend_from_slice(&[0; 4]);
    out
}

pub fn resolver(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    const NO_SPACE: u32 = 28;
    let give = |p: &mut Process, to: Buffer, data: &[u8]| {
        if data.len() as u64 > to.1 {
            return Ok(false);
        }
        p.mem.write_bytes(to.0, data).map(|()| true).map_err(|_| result::INVALID_ADDRESS)
    };
    match request.command {
        2 => {
            const NOT_FOUND: u32 = 1;
            let name = text(p, request.input_at(0))?;
            let Some(addresses) = look_up(p, &name) else { return Ok(()) };
            let data = host_entry(&name, &addresses);
            let found = !addresses.is_empty() && give(p, request.output_at(0), &data)?;
            reply.u32(if found { 0 } else { NOT_FOUND });
            reply.u32(0);
            reply.u32(if found { data.len() as u32 } else { 0 });
        }
        4 | 5 => {
            give(p, request.output_at(0), b"the name is not known\0")?;
        }
        6 => {
            let (node, service) = (text(p, request.input_at(0))?, text(p, request.input_at(1))?);
            let mut hints = [0; 24];
            if request.input_at(2).1 >= hints.len() as u64 {
                p.mem.read_bytes(request.input_at(2).0, &mut hints).map_err(|_| result::INVALID_ADDRESS)?;
            }
            let hint = |i: usize| u32::from_be_bytes(hints[i * 4..i * 4 + 4].try_into().unwrap());
            let port = match service.as_str() {
                "" => Some(0),
                "ftp" => Some(21),
                "http" => Some(80),
                "https" => Some(443),
                number => number.parse().ok(),
            };
            let addresses = match node.as_str() {
                "" if hint(1) & PASSIVE != 0 => Some(vec![Ipv4Addr::UNSPECIFIED]),
                "" => Some(vec![Ipv4Addr::LOCALHOST]),
                name if hint(1) & ONLY_NUMBERS != 0 => Some(name.parse().into_iter().collect()),
                name => look_up(p, name),
            };
            let Some(addresses) = addresses else { return Ok(()) };
            let all = [(1, 6), (2, 17)];
            let kinds: Vec<_> = all.into_iter().filter(|k| hint(3) == 0 || hint(3) == k.0).collect();
            let data = address_list(&addresses, port.unwrap_or(0), &kinds);
            let (errno, code) = match port {
                None => (0, SERVICE_NOT_KNOWN),
                _ if addresses.is_empty() => (0, NAME_NOT_KNOWN),
                _ if !give(p, request.output_at(0), &data)? => (NO_SPACE, NAME_NOT_KNOWN),
                _ => (0, 0),
            };
            reply.u32(errno);
            reply.u32(code);
            reply.u32(if code == 0 { data.len() as u32 } else { 0 });
        }
        7 => {
            // Addresses are their own names.
            let mut bytes = [0; ADDRESS_SIZE];
            p.mem.read_bytes(request.input_at(0).0, &mut bytes).map_err(|_| result::INVALID_ADDRESS)?;
            let address = parse_address(&bytes).unwrap_or(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
            let texts = [address.ip().to_string(), address.port().to_string()];
            for (i, text) in texts.iter().enumerate().filter(|(i, _)| request.output_at(*i).1 != 0) {
                give(p, request.output_at(i), format!("{text}\0").as_bytes())?;
            }
            reply.u32(0);
            reply.u32(0);
        }
        8 => reply.u32(1),
        9 => {}
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

// The connection.

pub fn network(_: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    match request.command {
        4 | 5 => reply.service(Simple { name: "nifm general", run: general }),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

const NOT_CONNECTED: u32 = 110 | 300 << 9;

fn general(p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
    let access = p.system.net.access;
    let is_on = access != Access::Off;
    let address = || match access {
        Access::Off => Err(NOT_CONNECTED),
        Access::Local => Ok(Ipv4Addr::LOCALHOST),
        Access::Open => own_address().ok_or(NOT_CONNECTED),
    };
    match request.command {
        4 => {
            // They are signaled when something changes, which has happened by now.
            let events = [p.new_event(true), p.new_event(true)];
            reply.service(Connection { events: Some(events) });
        }
        5 if is_on => {
            const PROFILE_SIZE: usize = 0x17c;
            output(p, request.output_at(0), &[0; PROFILE_SIZE]).map_err(|_| result::INVALID_ADDRESS)?;
        }
        5 => return Err(NOT_CONNECTED),
        12 => reply.bytes(&address()?.octets()),
        15 => {
            let ip = address()?.octets();
            let gateway = [ip[0], ip[1], ip[2], 1];
            // Automatic, the address, the mask and the way out. Then the same for two name servers.
            reply.bytes(&[1]);
            [ip, [255, 255, 255, 0], gateway].iter().for_each(|v| reply.bytes(v));
            reply.bytes(&[1]);
            [gateway, gateway].iter().for_each(|v| reply.bytes(v));
        }
        // Wireless, its best strength, and connected.
        18 if is_on => reply.bytes(&[1, 3, 4]),
        18 => return Err(NOT_CONNECTED),
        17 | 21 => reply.u8(is_on as u8),
        20 => reply.u8(0),
        _ => return Err(UNKNOWN_COMMAND),
    }
    Ok(())
}

/// A wish to be connected.
struct Connection {
    events: Option<[crate::Object; 2]>,
}

impl Service for Connection {
    fn name(&self) -> &'static str {
        "nifm request"
    }

    fn call(&mut self, p: &mut Process, request: &Request, reply: &mut Reply) -> Result<(), u32> {
        let is_on = p.system.net.access != Access::Off;
        match request.command {
            // Free, or available.
            0 => reply.u32(if is_on { 3 } else { 1 }),
            1 if !is_on => return Err(NOT_CONNECTED),
            2 => self.events.iter().flatten().for_each(|&e| reply.copy(e)),
            1 | 3..=25 => {}
            _ => return Err(UNKNOWN_COMMAND),
        }
        Ok(())
    }
}

mod host {
    //! Asking the host what a socket can do now, for which there is nothing in the libraries.

    use socket2::Socket;

    #[derive(Default)]
    pub struct Found {
        pub read: bool,
        pub write: bool,
        pub error: bool,
        pub closed: bool,
    }

    pub const PEEK: i32 = 2;

    #[cfg(windows)]
    mod system {
        pub type Handle = std::os::windows::io::RawSocket;
        pub const READ: i16 = 0x100;
        pub const WRITE: i16 = 0x10;
        pub const ERROR: i16 = 1;
        pub const CLOSED: i16 = 2;

        #[link(name = "ws2_32")]
        extern "system" {
            #[link_name = "WSAPoll"]
            pub fn poll(list: *mut super::Entry, count: u32, timeout: i32) -> i32;
        }
    }

    #[cfg(unix)]
    mod system {
        pub type Handle = std::os::fd::RawFd;
        pub const READ: i16 = 1;
        pub const WRITE: i16 = 4;
        pub const ERROR: i16 = 8;
        pub const CLOSED: i16 = 0x10;

        extern "C" {
            pub fn poll(list: *mut super::Entry, count: std::ffi::c_ulong, timeout: i32) -> i32;
        }
    }

    #[repr(C)]
    pub struct Entry {
        socket: system::Handle,
        wanted: i16,
        found: i16,
    }

    pub fn poll(socket: &Socket, read: bool, write: bool) -> Found {
        #[cfg(windows)]
        let handle = std::os::windows::io::AsRawSocket::as_raw_socket(socket);
        #[cfg(unix)]
        let handle = std::os::fd::AsRawFd::as_raw_fd(socket);
        let wanted = if read { system::READ } else { 0 } | if write { system::WRITE } else { 0 };
        let mut entry = Entry { socket: handle, wanted, found: 0 };
        // SAFETY: there is one entry, and the socket is open for as long as it is borrowed.
        if unsafe { system::poll(&mut entry, 1, 0) } <= 0 {
            return Found::default();
        }
        let has = |bits: i16| entry.found & bits != 0;
        Found {
            // The end can be read as well.
            read: read && has(system::READ | system::CLOSED),
            write: write && has(system::WRITE),
            error: has(system::ERROR),
            // Windows already says so when only the other side is done, which is just the end of what can be read.
            closed: cfg!(unix) && has(system::CLOSED),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net() -> Net {
        Net { access: Access::Local, ..Net::default() }
    }

    fn now() -> Pending {
        Pending { since: Instant::now(), done: 0 }
    }

    /// Repeats a call as a thread that waits does.
    fn wait<T>(mut call: impl FnMut() -> Outcome<T>) -> Result<T, u32> {
        for _ in 0..2000 {
            match call() {
                Ok(value) => return Ok(value),
                Err(Fail::Errno(errno)) => return Err(errno),
                Err(Fail::Wait) => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        panic!("this waits for ever");
    }

    #[test]
    fn streams() {
        let mut n = net();
        let server = wait(|| n.new_socket(2, 1)).unwrap() as u32;
        // Every address becomes that of this computer alone.
        wait(|| n.bind(server, SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))).unwrap();
        wait(|| n.listen(server, 5)).unwrap();
        let Some(SocketAddr::V4(at)) = n.open(server).ok().unwrap().socket.local_addr().unwrap().as_socket() else {
            panic!("this is not an IPv4 address")
        };
        assert_eq!(*at.ip(), Ipv4Addr::LOCALHOST);
        assert!(matches!(n.accept(server), Err(Fail::Wait)));

        let client = wait(|| n.new_socket(2, 1)).unwrap() as u32;
        wait(|| n.connect(client, at)).unwrap();
        let (peer, _) = wait(|| n.accept(server)).unwrap();
        let peer = peer as u32;
        assert_eq!(n.poll(peer, CAN_READ | CAN_WRITE), CAN_WRITE);
        assert_eq!(wait(|| n.send(client, b"hello", 0, None, &mut now())), Ok(5));
        assert_eq!(wait(|| n.receive(peer, 100, PEEK, &mut now())).unwrap().0, b"hello");
        assert_eq!(wait(|| n.receive(peer, 100, 0, &mut now())).unwrap().0, b"hello");

        // Without waiting there is nothing, and with a time limit there is nothing later.
        assert!(matches!(n.receive(peer, 100, DO_NOT_WAIT, &mut now()), Err(Fail::Errno(EAGAIN))));
        let limit = [0u64, 20_000].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
        wait(|| n.set_option(peer, 0xffff, 0x1006, &limit)).unwrap();
        let start = now();
        assert_eq!(wait(|| n.receive(peer, 100, 0, &mut { start })).err(), Some(EAGAIN));
        assert!(start.since.elapsed() >= Duration::from_millis(20));

        // More than fits into the buffers of the host, so that the sender has to wait.
        let data: Vec<u8> = (0..4_000_000u32).map(|i| (i % 251) as u8).collect();
        let (mut sending, mut sent, mut received) = (now(), None, Vec::new());
        while received.len() < data.len() {
            if sent.is_none() {
                sent = n.send(client, &data, 0, None, &mut sending).ok();
            }
            if let Ok((piece, _)) = n.receive(peer, 1 << 16, DO_NOT_WAIT, &mut now()) {
                received.extend(piece);
            }
        }
        assert!(received == data && sent == Some(data.len() as i32));

        // The end of a connection reads as nothing. As long as this side can send, it has not hung up.
        n.sockets[client as usize - FIRST] = None;
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(n.poll(peer, CAN_READ), CAN_READ);
        assert_eq!(wait(|| n.receive(peer, 100, 0, &mut now())).unwrap().0, b"");
        assert_eq!(wait(|| n.send(client, b"x", 0, None, &mut now())), Err(EBADF));
    }

    #[test]
    fn datagrams_and_refusals() {
        let mut n = net();
        let [a, b] = [0; 2].map(|_| wait(|| n.new_socket(2, 2)).unwrap() as u32);
        let local = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
        wait(|| n.bind(a, local)).unwrap();
        let at = n.open(a).ok().unwrap().socket.local_addr().unwrap().as_socket_ipv4().unwrap();
        assert_eq!(wait(|| n.send(b, b"datagram", 0, Some(at), &mut now())), Ok(8));
        // The rest of a datagram is lost.
        assert_eq!(wait(|| n.receive(a, 4, 0, &mut now())).unwrap().0, b"data");
        assert!(matches!(n.receive(a, 4, DO_NOT_WAIT, &mut now()), Err(Fail::Errno(EAGAIN))));

        // IPv6 and other kinds do not exist on the console.
        assert_eq!(wait(|| n.new_socket(28, 1)), Err(EAFNOSUPPORT));
        assert_eq!(wait(|| n.new_socket(2, 3)), Err(EPROTONOSUPPORT));
    }

    #[test]
    fn names() {
        let entry = host_entry("me", &[Ipv4Addr::new(1, 2, 3, 4)]);
        assert_eq!(entry, [109, 101, 0, 0, 0, 0, 0, 0, 2, 0, 4, 0, 0, 0, 1, 4, 3, 2, 1]);
        let list = address_list(&[Ipv4Addr::new(1, 2, 3, 4)], 80, &[(1, 6)]);
        assert_eq!(list[..4], [0xbe, 0xef, 0xca, 0xfe]);
        assert_eq!(list[24..32], [16, 2, 80, 0, 4, 3, 2, 1]);
        assert_eq!(list.len(), 24 + 16 + 1 + 4);
    }
}
