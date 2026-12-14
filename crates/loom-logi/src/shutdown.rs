use crate::Error;

pub(super) fn stop_agent(
    request_close: impl FnOnce() -> bool,
    mut exited: impl FnMut(u32) -> Result<bool, Error>,
    terminate: impl FnOnce() -> Result<(), Error>,
) -> Result<(), Error> {
    let grace = if request_close() { 2_000 } else { 0 };
    if exited(grace)? {
        return Ok(());
    }
    if let Err(error) = terminate() {
        // The process may exit after the grace wait but before termination.
        return if exited(0)? { Ok(()) } else { Err(error) };
    }
    if exited(5_000)? {
        Ok(())
    } else {
        Err(Error::Process(
            "agent did not exit within five seconds".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn graceful_exit_does_not_terminate() {
        let calls = RefCell::new(Vec::new());
        stop_agent(
            || {
                calls.borrow_mut().push("close");
                true
            },
            |timeout| {
                assert_eq!(timeout, 2_000);
                calls.borrow_mut().push("grace");
                Ok(true)
            },
            || panic!("a graceful exit must not terminate the agent"),
        )
        .unwrap();
        assert_eq!(*calls.borrow(), ["close", "grace"]);
    }

    #[test]
    fn missing_or_unresponsive_window_falls_back_to_termination() {
        for sent in [true, false] {
            let calls = RefCell::new(Vec::new());
            stop_agent(
                || {
                    calls.borrow_mut().push("close");
                    sent
                },
                |timeout| match timeout {
                    2_000 if sent => {
                        calls.borrow_mut().push("grace");
                        Ok(false)
                    }
                    0 if !sent => {
                        calls.borrow_mut().push("poll");
                        Ok(false)
                    }
                    5_000 => {
                        calls.borrow_mut().push("force wait");
                        Ok(true)
                    }
                    _ => panic!("unexpected wait {timeout}"),
                },
                || {
                    calls.borrow_mut().push("terminate");
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(
                *calls.borrow(),
                [
                    "close",
                    if sent { "grace" } else { "poll" },
                    "terminate",
                    "force wait"
                ]
            );
        }
    }
}
