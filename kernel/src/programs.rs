//! Built-in program images. The build packs the verifier programs into the image.

pub const INIT: &[u8] = include_bytes!("../../build/programs/init.bin");
pub const ISOLATION: &[u8] = include_bytes!("../../build/programs/isolation.bin");
pub const ISOLATION_PEER: &[u8] = include_bytes!("../../build/programs/isolation-peer.bin");
pub const IPC: &[u8] = include_bytes!("../../build/programs/ipc.bin");
pub const IPC_PEER: &[u8] = include_bytes!("../../build/programs/ipc-peer.bin");
pub const CAP: &[u8] = include_bytes!("../../build/programs/cap.bin");
pub const CAP_PEER: &[u8] = include_bytes!("../../build/programs/cap-peer.bin");
pub const FS: &[u8] = include_bytes!("../../build/programs/fs.bin");
pub const FS_STRESS: &[u8] = include_bytes!("../../build/programs/fs-stress.bin");
pub const FS_RECOVER: &[u8] = include_bytes!("../../build/programs/fs-recover.bin");
pub const NET: &[u8] = include_bytes!("../../build/programs/net.bin");
pub const API: &[u8] = include_bytes!("../../build/programs/api.bin");
pub const API_PEER: &[u8] = include_bytes!("../../build/programs/api-peer.bin");

pub fn lookup(name: &[u8]) -> Option<&'static [u8]> {
    if name == b"/init" {
        Some(INIT)
    } else if name == b"/gate/isolation" {
        Some(ISOLATION)
    } else if name == b"/peer/isolation" {
        Some(ISOLATION_PEER)
    } else if name == b"/gate/ipc" {
        Some(IPC)
    } else if name == b"/peer/ipc" {
        Some(IPC_PEER)
    } else if name == b"/gate/cap" {
        Some(CAP)
    } else if name == b"/peer/cap" {
        Some(CAP_PEER)
    } else if name == b"/gate/fs" {
        Some(FS)
    } else if name == b"/gate/fs-stress" {
        Some(FS_STRESS)
    } else if name == b"/gate/fs-recover" {
        Some(FS_RECOVER)
    } else if name == b"/gate/net" {
        Some(NET)
    } else if name == b"/gate/api" {
        Some(API)
    } else if name == b"/peer/api" {
        Some(API_PEER)
    } else {
        None
    }
}
