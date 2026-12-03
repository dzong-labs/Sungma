use std::{
    error::Error,
    fmt::{self, Debug, Display},
};

/// One problem per line, so a refusal reads as a list.
#[derive(Debug, PartialEq, Eq)]
pub struct Problems<E>(pub Vec<E>);

impl<E: Display> Problems<E> {
    /// For replies and errors that must stay on one line.
    pub fn joined(&self, separator: &str) -> String {
        let problems: Vec<_> = self.0.iter().map(ToString::to_string).collect();
        problems.join(separator)
    }
}

impl<E: Display> Display for Problems<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, problem) in self.0.iter().enumerate() {
            if at > 0 {
                f.write_str("\n")?;
            }
            problem.fmt(f)?;
        }
        Ok(())
    }
}

impl<E: Debug + Display> Error for Problems<E> {}
