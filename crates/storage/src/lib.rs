use fs_security::TemplateSet;
#[derive(Debug, PartialEq)]
pub enum StoreError {
    Missing,
    Corrupt,
    Unavailable,
    Unauthorized,
    InvalidEnrollment,
}
pub trait TemplateStore {
    fn load(&self) -> Result<TemplateSet, StoreError>;
    fn save(&mut self, templates: &TemplateSet) -> Result<(), StoreError>;
}
#[derive(Default)]
pub struct MockStore(Option<TemplateSet>);
impl TemplateStore for MockStore {
    fn load(&self) -> Result<TemplateSet, StoreError> {
        self.0.clone().ok_or(StoreError::Missing)
    }
    fn save(&mut self, templates: &TemplateSet) -> Result<(), StoreError> {
        self.0 = Some(templates.clone());
        Ok(())
    }
}

#[cfg(any(windows, test))]
mod protected;
#[cfg(windows)]
mod vault;
#[cfg(windows)]
pub use vault::{WindowsEnrollment, WindowsVault};
pub mod desktop;
