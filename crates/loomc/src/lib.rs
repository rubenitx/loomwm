use std::io::{self, BufRead, BufReader, Read, Write};

use loom_win32::protocol::WireRequest;
use serde_json::Value;

pub mod mcp;

const USAGE: &str =
    "Usage: loomc <command words...> | state | subscribe | mcp | --help | --version";
const NOT_RUNNING: &str = "loomwm is not running";

/// Run the CLI with an injectable transport and output streams.
pub fn run<T: Read + Write>(
    args: &[String],
    connect: impl FnOnce() -> io::Result<T>,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> i32 {
    let output = match args {
        [first] if first == "--help" => return exit_line(stdout, USAGE, 0),
        [first] if first == "--version" => {
            return exit_line(stdout, concat!("loomc ", env!("CARGO_PKG_VERSION")), 0);
        }
        [first] if first == "state" => Output::State,
        [first] if first == "subscribe" => Output::Subscribe,
        [first, ..]
            if !first.trim().is_empty()
                && !first.starts_with('-')
                && !matches!(first.as_str(), "state" | "subscribe") =>
        {
            Output::Command(args.join(" "))
        }
        _ => return exit_line(stderr, USAGE, 2),
    };

    let pipe = match connect() {
        Ok(pipe) => pipe,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return exit_line(stderr, NOT_RUNNING, 3);
        }
        Err(error) => return exit_line(stderr, &error.to_string(), 1),
    };

    match exchange(pipe, output, stdout) {
        Ok(()) => 0,
        Err(error) => exit_line(stderr, &error.to_string(), 1),
    }
}

fn exit_line(writer: &mut impl Write, message: &str, code: i32) -> i32 {
    match writeln!(writer, "{message}") {
        Ok(()) => code,
        Err(_) => 1,
    }
}

enum Output {
    Command(String),
    State,
    Subscribe,
}

fn exchange<T: Read + Write>(
    mut pipe: T,
    output: Output,
    stdout: &mut impl Write,
) -> io::Result<()> {
    let request = match output {
        Output::Command(text) => WireRequest::Command(text),
        Output::State => WireRequest::Query("state".into()),
        Output::Subscribe => WireRequest::Subscribe(true),
    };
    serde_json::to_writer(&mut pipe, &request)?;
    pipe.write_all(b"\n")?;
    pipe.flush()?;

    let mut pipe = BufReader::new(pipe);
    let mut line = String::new();
    let mut received = false;
    loop {
        line.clear();
        if pipe.read_line(&mut line)? == 0 && received {
            return Ok(());
        }
        if !line.ends_with('\n') {
            return Err(io::Error::other("loomwm disconnected before replying"));
        }
        let response: Value = serde_json::from_str(&line)?;
        match response["ok"].as_bool() {
            Some(true) => {}
            Some(false) => {
                return Err(io::Error::other(
                    response["error"]
                        .as_str()
                        .unwrap_or("loomwm returned an error"),
                ));
            }
            None => return Err(io::Error::other("invalid response from loomwm")),
        }

        if matches!(request, WireRequest::Command(_)) {
            return Ok(());
        }
        if !response["state"].is_object() {
            return Err(io::Error::other("invalid state response from loomwm"));
        }
        if matches!(request, WireRequest::Query(_)) {
            serde_json::to_writer_pretty(&mut *stdout, &response)?;
            return stdout.write_all(b"\n");
        }
        stdout.write_all(line.as_bytes())?;
        stdout.flush()?;
        received = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct Pipe<'a> {
        replies: Cursor<&'a str>,
        requests: &'a mut Vec<u8>,
    }

    impl Read for Pipe<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.replies.read(buf)
        }
    }

    impl Write for Pipe<'_> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.requests.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn invoke<T: Read + Write>(
        args: &[&str],
        connect: impl FnOnce() -> io::Result<T>,
    ) -> (i32, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(
            &args.iter().map(|arg| (*arg).into()).collect::<Vec<_>>(),
            connect,
            &mut out,
            &mut err,
        );
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    fn no_connection() -> io::Result<Cursor<Vec<u8>>> {
        panic!("this invocation must not open the pipe");
    }

    #[test]
    fn usage_errors_do_not_connect() {
        for args in [
            &[][..],
            &["--unexpected"],
            &["state", "extra"],
            &["subscribe", "extra"],
            &["--help", "extra"],
            &["--version", "extra"],
        ] {
            assert_eq!(
                invoke(args, no_connection),
                (2, "".into(), format!("{USAGE}\n"))
            );
        }
    }

    #[test]
    fn help_and_version_do_not_connect() {
        assert_eq!(
            invoke(&["--help"], no_connection),
            (0, format!("{USAGE}\n"), "".into())
        );
        assert_eq!(
            invoke(&["--version"], no_connection),
            (
                0,
                concat!("loomc ", env!("CARGO_PKG_VERSION"), "\n").into(),
                "".into()
            )
        );
    }

    #[test]
    fn missing_daemon_is_exit_three() {
        for args in [&["focus", "left"][..], &["state"], &["subscribe"]] {
            assert_eq!(
                invoke(args, || Err::<Cursor<Vec<u8>>, _>(
                    io::ErrorKind::NotFound.into()
                )),
                (3, "".into(), format!("{NOT_RUNNING}\n"))
            );
        }
    }

    #[test]
    fn joins_command_words_and_prints_daemon_errors() {
        let mut requests = Vec::new();
        assert_eq!(
            invoke(&["focus", "left"], || Ok(Pipe {
                replies: Cursor::new("{\"ok\":true}\n"),
                requests: &mut requests,
            })),
            (0, "".into(), "".into())
        );
        assert_eq!(requests, b"{\"command\":\"focus left\"}\n");

        requests.clear();
        assert_eq!(
            invoke(&["focus", "sideways"], || Ok(Pipe {
                replies: Cursor::new("{\"ok\":false,\"error\":\"invalid command\"}\n"),
                requests: &mut requests,
            })),
            (1, "".into(), "invalid command\n".into())
        );
        assert_eq!(requests, b"{\"command\":\"focus sideways\"}\n");
    }

    #[test]
    fn pretty_prints_queries_and_streams_each_subscription_line() {
        let mut requests = Vec::new();
        let first = "{\"ok\":true,\"state\":{\"focused_window\":null}}\n";
        let second = "{\"ok\":true,\"state\":{\"focused_window\":42}}\n";
        assert_eq!(
            invoke(&["state"], || Ok(Pipe {
                replies: Cursor::new(first),
                requests: &mut requests,
            })),
            (
                0,
                "{\n  \"ok\": true,\n  \"state\": {\n    \"focused_window\": null\n  }\n}\n".into(),
                "".into()
            )
        );
        assert_eq!(requests, b"{\"query\":\"state\"}\n");

        requests.clear();
        let stream = format!("{first}{second}");
        assert_eq!(
            invoke(&["subscribe"], || Ok(Pipe {
                replies: Cursor::new(&stream),
                requests: &mut requests,
            })),
            (0, stream.clone(), "".into())
        );
        assert_eq!(requests, b"{\"subscribe\":true}\n");
    }
}
