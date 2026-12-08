use super::*;

impl<H: Host> Runtime<'_, H> {
    pub(super) fn file_path(
        &mut self,
        variables: &mut HashMap<String, Value>,
        expression: &Expr,
    ) -> Result<String, RuntimeError> {
        match self.evaluate(variables, expression)? {
            Value::String(path) if !path.is_empty() => Ok(path),
            Value::String(_) => Err(runtime_error("file name cannot be empty")),
            _ => Err(runtime_error("file identifier must evaluate to a STRING")),
        }
    }

    pub(super) fn open_file(&mut self, path: String, mode: FileMode) -> Result<(), RuntimeError> {
        if self.open_files.contains_key(&path) {
            return Err(runtime_error(format!("file {path} is already open")));
        }
        self.host.open_file(&path, mode).map_err(runtime_error)?;
        self.open_files.insert(path, mode);
        Ok(())
    }

    pub(super) fn require_file_mode(
        &self,
        path: &str,
        expected: &[FileMode],
    ) -> Result<(), RuntimeError> {
        let Some(mode) = self.open_files.get(path) else {
            return Err(runtime_error(format!("file {path} is not open")));
        };
        if expected.contains(mode) {
            Ok(())
        } else {
            Err(runtime_error(format!(
                "file {path} is open in the wrong mode"
            )))
        }
    }

    pub(super) fn file_eof(&mut self, path: &str) -> Result<bool, RuntimeError> {
        self.require_file_mode(path, &[FileMode::Read])?;
        self.host.file_eof(path).map_err(runtime_error)
    }

    pub(super) fn close_open_files(&mut self) -> Result<(), RuntimeError> {
        let paths = self.open_files.keys().cloned().collect::<Vec<_>>();
        let mut first_error = None;
        for path in paths {
            if let Err(error) = self.host.close_file(&path) {
                first_error.get_or_insert_with(|| runtime_error(error));
            }
            self.open_files.remove(&path);
        }
        first_error.map_or(Ok(()), Err)
    }
}
