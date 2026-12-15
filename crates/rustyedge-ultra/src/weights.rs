//! Loading named tensors from a converted model file.

use safetensors::{Dtype, SafeTensors};

/// Why a model file could not be loaded.
#[derive(Debug)]
pub struct LoadError(String);

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot load the model: {}", self.0)
    }
}

impl std::error::Error for LoadError {}

pub struct Weights<'a> {
    file: SafeTensors<'a>,
}

impl<'a> Weights<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, LoadError> {
        let file = SafeTensors::deserialize(bytes).map_err(|e| LoadError(e.to_string()))?;
        Ok(Self { file })
    }

    pub fn contains(&self, name: &str) -> bool {
        self.file.tensor(name).is_ok()
    }

    /// Reads a tensor whose shape must be `shape`, ignoring dimensions of size one.
    pub fn get(&self, name: &str, shape: &[usize]) -> Result<Vec<f32>, LoadError> {
        let tensor = self
            .file
            .tensor(name)
            .map_err(|e| LoadError(format!("{name}: {e}")))?;
        let real = |dims: &[usize]| dims.iter().copied().filter(|&d| d != 1).collect::<Vec<_>>();
        if tensor.dtype() != Dtype::F32 || real(tensor.shape()) != real(shape) {
            return Err(LoadError(format!(
                "{name} is {:?} {:?}, expected F32 {shape:?}",
                tensor.dtype(),
                tensor.shape()
            )));
        }
        let (values, _) = tensor.data().as_chunks::<4>();
        Ok(values.iter().map(|&b| f32::from_le_bytes(b)).collect())
    }
}
