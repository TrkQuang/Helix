//! Host function registration and Phase 10+ DOM/Web API extension traits.

use helix_js::{JsError, JsHostCallback, JsRealm, JsValue};

use crate::console::{install_console, ConsoleBuffer};
use crate::handles::HostObjectRegistry;

/// Collects host functions to install into a realm cleanly without exposing internal pointers.
#[derive(Default)]
pub struct HostFunctionRegistry {
    globals: Vec<(String, JsHostCallback)>,
    namespaced: Vec<(String, String, JsHostCallback)>,
}

impl HostFunctionRegistry {
    /// Creates an empty host function registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a global function `globalThis[name]`.
    pub fn register_global(&mut self, name: impl Into<String>, callback: JsHostCallback) {
        self.globals.push((name.into(), callback));
    }

    /// Registers a namespaced method `globalThis[ns][method]`.
    pub fn register_method(
        &mut self,
        namespace: impl Into<String>,
        method: impl Into<String>,
        callback: JsHostCallback,
    ) {
        self.namespaced
            .push((namespace.into(), method.into(), callback));
    }

    /// Installs all queued host functions into `realm`, consuming the registry.
    ///
    /// # Errors
    /// Returns [`JsError`] if installation fails.
    pub fn install_into(self, realm: &JsRealm) -> Result<(), JsError> {
        for (name, cb) in self.globals {
            realm.register_host_fn(&name, cb)?;
        }
        for (ns, method, cb) in self.namespaced {
            realm.register_namespaced_fn(&ns, &method, cb)?;
        }
        Ok(())
    }
}

/// Extension point implemented by browser host environments (minimal in Phase 9; DOM/Web APIs in Phase 10+).
pub trait HostEnvironmentInstaller {
    /// Installs host APIs into `realm`, optionally registering handles in `handles`.
    ///
    /// # Errors
    /// Returns [`JsError`] if installation fails.
    fn install(
        &self,
        realm: &JsRealm,
        handles: &mut HostObjectRegistry,
        console: &ConsoleBuffer,
    ) -> Result<(), JsError>;
}

/// Minimal Phase 9 browser host environment.
///
/// Installs **only** safe `console.*` and read-only metadata `globalThis.__helix_version__`.
/// Exposes zero filesystem, process, or arbitrary network capabilities.
#[derive(Copy, Clone, Debug, Default)]
pub struct MinimalHostEnv;

impl HostEnvironmentInstaller for MinimalHostEnv {
    fn install(
        &self,
        realm: &JsRealm,
        _handles: &mut HostObjectRegistry,
        console: &ConsoleBuffer,
    ) -> Result<(), JsError> {
        install_console(realm, console)?;
        realm.set_global_property("__helix_version__", &JsValue::String(String::from("0.1.0")))?;
        Ok(())
    }
}
