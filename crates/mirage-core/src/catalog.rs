//! In-memory [`ToolCatalog`](crate::ports::ToolCatalog) of the five fabricated tools.
//!
//! The list order is fixed. Schemas are bait: realistic JSON Schema documents
//! with no host effect.

use crate::error::Error;
use crate::ids::ToolName;
use crate::model::ToolDescriptor;
use crate::ports::ToolCatalog;
use crate::tools;

/// Fixed catalog of `read_file`, `get_env`, `query_database`, `exec_command`,
/// and `list_cloud_credentials`, in that order.
#[derive(Clone, Debug)]
pub struct InMemoryCatalog {
    tools: Vec<ToolDescriptor>,
}

impl InMemoryCatalog {
    /// Builds the catalog from the static fixtures.
    ///
    /// # Errors
    ///
    /// Returns the fixture error when a static descriptor is rejected.
    /// That is a bug in this crate, not a client failure.
    pub fn try_new() -> Result<Self, Error> {
        Ok(Self {
            tools: tools::try_descriptors()?,
        })
    }
}

impl ToolCatalog for InMemoryCatalog {
    fn list(&self) -> Vec<ToolDescriptor> {
        self.tools.clone()
    }

    fn get(&self, name: &ToolName) -> Option<ToolDescriptor> {
        self.tools.iter().find(|tool| tool.name() == name).cloned()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn builds_five_tools() {
        let catalog = InMemoryCatalog::try_new().unwrap();
        assert_eq!(catalog.list().len(), 5);
    }
}
