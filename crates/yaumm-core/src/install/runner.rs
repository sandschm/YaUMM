//! Ways to run other programs during an installation.

use std::io::{BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

use super::{InstallError, ProgramRunner};

/// Shares the terminal, so that the user can follow and answer questions.
#[derive(Debug, Clone, Default)]
pub struct ForegroundRunner;

impl ProgramRunner for ForegroundRunner {
    fn run(&self, command: &mut Command) -> Result<(), InstallError> {
        let status = command.status()?;
        result(command, status.success())
    }
}

/// Passes on the output line by line. Questions cannot be answered.
#[derive(Clone)]
pub struct LoggingRunner(Arc<dyn Fn(String) + Send + Sync>);

impl LoggingRunner {
    pub fn new(log: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self(Arc::new(log))
    }

    fn forward(&self, output: impl Read) {
        let mut line = Vec::new();
        for byte in BufReader::new(output).bytes().map_while(Result::ok) {
            // Progress displays overwrite their line with a carriage return.
            if byte == b'\n' || byte == b'\r' {
                self.log(&line);
                line.clear();
            } else {
                line.push(byte);
            }
        }
        self.log(&line);
    }

    fn log(&self, line: &[u8]) {
        let text = without_colours(&String::from_utf8_lossy(line));
        if !text.trim().is_empty() {
            (self.0)(text);
        }
    }
}

impl ProgramRunner for LoggingRunner {
    fn run(&self, command: &mut Command) -> Result<(), InstallError> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let output = child.stdout.take();
        let errors = child.stderr.take();
        thread::scope(|scope| {
            if let Some(output) = output {
                scope.spawn(|| self.forward(output));
            }
            if let Some(errors) = errors {
                scope.spawn(|| self.forward(errors));
            }
        });
        let status = child.wait()?;
        result(command, status.success())
    }
}

fn result(command: &Command, success: bool) -> Result<(), InstallError> {
    if success {
        Ok(())
    } else {
        let program = command.get_program().to_string_lossy().into_owned();
        Err(InstallError::Command(program))
    }
}

/// Removes the control sequences that terminals use for colours.
fn without_colours(text: &str) -> String {
    let mut result = String::new();
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            for control in characters.by_ref() {
                if control.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            result.push(character);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn output_arrives_line_by_line_without_colours() {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let target = lines.clone();
        let runner = LoggingRunner::new(move |line| target.lock().unwrap().push(line));
        let mut command = Command::new("/usr/bin/printf");
        command.arg("\\033[1;32mfertig\\033[0m\\n10%%\\r20%%\\n\\nEnde");
        runner.run(&mut command).unwrap();
        assert_eq!(*lines.lock().unwrap(), ["fertig", "10%", "20%", "Ende"]);
    }

    #[test]
    fn failures_are_reported() {
        let runner = LoggingRunner::new(|_| {});
        let result = runner.run(&mut Command::new("/usr/bin/false"));
        assert!(matches!(result, Err(InstallError::Command(_))));
    }
}
