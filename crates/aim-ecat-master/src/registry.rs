//! EtherCAT slave device registry keyed by `(vendor_id, product_code)`,
//! matching `aim::ecat::device::DeviceRegistry` in `EcatV2_Master`.

use std::collections::HashMap;

use aim_ecat_protocol::pdo::{AIM_VENDOR_ID, AimModuleSpec};

/// Registered EtherCAT slave model metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceEntry {
    pub vendor_id: u32,
    pub product_code: u32,
    pub name: String,
    pub kind: RegisteredKind,
}

/// Kind of EtherCAT slave registered in [`DeviceRegistry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisteredKind {
    /// Official AIM Universal Module (`H750`, `H750 Large PDO`, `HPM6E80`).
    AimUniversal(AimModuleSpec),
    /// Third-party EtherCAT slave (e.g., `SBT908E` load cell amplifier).
    ThirdParty {
        rx_pdo_len: usize,
        tx_pdo_len: usize,
    },
}

/// Registry mapping `(vendor_id, product_code)` to supported slave definitions.
#[derive(Debug, Default, Clone)]
pub struct DeviceRegistry {
    entries: HashMap<(u32, u32), DeviceEntry>,
}

impl DeviceRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a registry pre-populated with all official AIM Universal Modules
    /// (`EthercatNode::register_components` in `EcatV2_Master`).
    pub fn with_aim_defaults() -> Self {
        let mut reg = Self::new();
        reg.register_aim_module(AimModuleSpec::H750_UNIVERSAL);
        reg.register_aim_module(AimModuleSpec::H750_UNIVERSAL_LARGE_PDO);
        reg.register_aim_module(AimModuleSpec::HPM6E80_UNIVERSAL);
        reg
    }

    pub fn register_aim_module(&mut self, spec: AimModuleSpec) {
        self.entries.insert(
            (AIM_VENDOR_ID, spec.product_code),
            DeviceEntry {
                vendor_id: AIM_VENDOR_ID,
                product_code: spec.product_code,
                name: spec.name.to_string(),
                kind: RegisteredKind::AimUniversal(spec),
            },
        );
    }

    pub fn register_third_party(
        &mut self,
        vendor_id: u32,
        product_code: u32,
        name: impl Into<String>,
        rx_pdo_len: usize,
        tx_pdo_len: usize,
    ) {
        self.entries.insert(
            (vendor_id, product_code),
            DeviceEntry {
                vendor_id,
                product_code,
                name: name.into(),
                kind: RegisteredKind::ThirdParty {
                    rx_pdo_len,
                    tx_pdo_len,
                },
            },
        );
    }

    pub fn find(&self, vendor_id: u32, product_code: u32) -> Option<&DeviceEntry> {
        self.entries.get(&(vendor_id, product_code))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aim_default_registry_contains_all_official_modules() {
        let reg = DeviceRegistry::with_aim_defaults();
        assert_eq!(reg.len(), 3);
        assert!(reg.find(AIM_VENDOR_ID, 3).is_some());
        assert!(reg.find(AIM_VENDOR_ID, 4).is_some());
        assert!(reg.find(AIM_VENDOR_ID, 5).is_some());
        assert!(reg.find(0xDEAD_BEEF, 1).is_none());
    }
}
