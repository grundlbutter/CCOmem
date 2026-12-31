//! The program's command line.

use crate::world::KEPT;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

/// What the program says when it is started without a way to run, or with one that it does
/// not understand.
pub const USAGE: &str = "\
ccomem-reader reads a person's own Classic Conquer characters from their running game client.
It has four ways to start:

  ccomem-reader service [--on-demand]
      Only Windows starts it in this way, as a service. With --on-demand it ends by itself
      30 seconds after the last program that asked it has left, or 60 seconds after its
      start when none came.

  ccomem-reader prompt
      The same without a service. It takes administrator rights, runs only from its folder
      in Program Files, and ends by itself in the same way.

  ccomem-reader console --stand-in <process id> --data <folder> [--raw] [--keep <seconds>]
      For tests and for people who write other tools. It reads only the one process with
      that id, which must be named ImConquer.exe, and keeps its files in that folder. It
      prints the names of its pipes and ends when its standard input closes. With --raw it
      serves the raw pipe as well. With --keep it closes the process so many seconds after
      the last program has left, from 1 to 60. It does not run with administrator rights.

  ccomem-reader version
      Prints the version.";

/// The way the program was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Way {
    /// `service [--on-demand]`: as a Windows service.
    Service {
        /// Whether it ends by itself when nobody asks it.
        on_demand: bool,
    },
    /// `prompt`: with administrator rights and without a service.
    Prompt,
    /// `console --stand-in <pid> --data <folder> [--raw] [--keep <seconds>]`: for tests.
    Console(Console),
    /// `version`: only say which version this is.
    Version,
}

/// What `console` was started with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Console {
    /// The one process that is read.
    pub stand_in: u32,
    /// The folder for the reader's files.
    pub data: PathBuf,
    /// Whether the raw pipe is served.
    pub raw: bool,
    /// How long the process stays open after the last program has left. Only this way of
    /// running can change that, and it cannot make it longer.
    pub keep: Duration,
}

/// Reads the arguments that follow the program's name. `None` when they are not one of the
/// four ways, whole and with nothing more.
pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Option<Way> {
    let mut arguments = arguments.into_iter();
    let way = match arguments.next()?.to_str()? {
        "service" => match arguments.next() {
            None => Way::Service { on_demand: false },
            Some(word) if word == "--on-demand" => Way::Service { on_demand: true },
            Some(_) => return None,
        },
        "prompt" => Way::Prompt,
        "version" => Way::Version,
        "console" => return console(arguments).map(Way::Console),
        _ => return None,
    };
    arguments.next().is_none().then_some(way)
}

fn console(mut arguments: impl Iterator<Item = OsString>) -> Option<Console> {
    let (mut stand_in, mut data, mut raw, mut keep) = (None, None, false, None);
    while let Some(argument) = arguments.next() {
        match argument.to_str()? {
            "--stand-in" if stand_in.is_none() => {
                stand_in = Some(arguments.next()?.to_str()?.parse().ok()?);
            }
            "--data" if data.is_none() => data = Some(PathBuf::from(arguments.next()?)),
            "--raw" if !raw => raw = true,
            "--keep" if keep.is_none() => {
                let seconds = arguments.next()?.to_str()?.parse().ok()?;
                let time = Duration::from_secs(seconds);
                keep = Some(time).filter(|time| !time.is_zero() && *time <= KEPT);
                keep?;
            }
            _ => return None,
        }
    }
    Some(Console {
        stand_in: stand_in?,
        data: data?,
        raw,
        keep: keep.unwrap_or(KEPT),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(line: &str) -> Option<Way> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn the_four_ways() {
        let service = |on_demand| Some(Way::Service { on_demand });
        assert_eq!(read("service"), service(false));
        assert_eq!(read("service --on-demand"), service(true));
        assert_eq!(read("prompt"), Some(Way::Prompt));
        assert_eq!(read("version"), Some(Way::Version));
        let console = |raw, keep| {
            Some(Way::Console(Console {
                stand_in: 12,
                data: PathBuf::from("files"),
                raw,
                keep: Duration::from_secs(keep),
            }))
        };
        assert_eq!(
            read("console --stand-in 12 --data files"),
            console(false, 60)
        );
        assert_eq!(
            read("console --stand-in 12 --keep 1 --data files"),
            console(false, 1)
        );
        assert_eq!(
            read("console --raw --data files --stand-in 12"),
            console(true, 60)
        );
    }

    #[test]
    fn everything_else_is_none() {
        for line in [
            "",
            "Service",
            "service now",
            "service --on-demand now",
            "service --on-demand --on-demand",
            "service --keep 2",
            "on-demand",
            "prompt --on-demand",
            "prompt --keep 2",
            "console --stand-in 12 --data files --on-demand",
            "console --stand-in 12 --data files --keep",
            "console --stand-in 12 --data files --keep 0",
            "console --stand-in 12 --data files --keep 61",
            "console --stand-in 12 --data files --keep 2 --keep 2",
            "version 2",
            "--help",
            "console",
            "console --stand-in 12",
            "console --data files",
            "console --stand-in --data files",
            "console --stand-in twelve --data files",
            "console --stand-in -1 --data files",
            "console --stand-in 4294967296 --data files",
            "console --stand-in 12 --data",
            "console --stand-in 12 --data files more",
            "console --stand-in 12 --stand-in 13 --data files",
            "console --stand-in 12 --data files --data others",
            "console --stand-in 12 --data files --raw --raw",
        ] {
            assert_eq!(read(line), None, "{line:?}");
        }
    }
}
