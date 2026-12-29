//! Minimal standalone Android JNI bridge for `dev.wolremote.WolVpnService`
//! powered by the shared `wol-tunnel` (`boringtun`) crate.

pub use wol_tunnel::{self as tunnel, DecapAction, TunnelSession};

#[cfg(target_os = "android")]
pub mod android_vpn {
    use crate::tunnel::{DecapAction, TunnelSession};
    use jni::objects::{JByteArray, JClass, JString};
    use jni::sys::{jbyteArray, jlong};
    use jni::JNIEnv;
    use std::sync::Mutex;

    struct Handle {
        session: Mutex<TunnelSession>,
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_wolremote_WolVpnService_nativeCreate(
        mut env: JNIEnv,
        _class: JClass,
        client_priv_b64: JString,
        server_pub_b64: JString,
    ) -> jlong {
        let priv_key: String = match env.get_string(&client_priv_b64) {
            Ok(s) => s.into(),
            Err(_) => return 0,
        };
        let pub_key: String = match env.get_string(&server_pub_b64) {
            Ok(s) => s.into(),
            Err(_) => return 0,
        };
        match TunnelSession::new(&priv_key, &pub_key) {
            Ok(session) => Box::into_raw(Box::new(Handle {
                session: Mutex::new(session),
            })) as jlong,
            Err(_) => 0,
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_wolremote_WolVpnService_nativeInitiateHandshake(
        env: JNIEnv,
        _class: JClass,
        ptr: jlong,
    ) -> jbyteArray {
        if ptr == 0 {
            return std::ptr::null_mut();
        }
        let handle = unsafe { &*(ptr as *const Handle) };
        let mut sess = match handle.session.lock() {
            Ok(s) => s,
            Err(_) => return std::ptr::null_mut(),
        };
        match sess.initiate_handshake() {
            Some(bytes) => env
                .byte_array_from_slice(&bytes)
                .map(|a| a.into_raw())
                .unwrap_or(std::ptr::null_mut()),
            None => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_wolremote_WolVpnService_nativeEncapsulate(
        env: JNIEnv,
        _class: JClass,
        ptr: jlong,
        ip_packet: JByteArray,
    ) -> jbyteArray {
        if ptr == 0 {
            return std::ptr::null_mut();
        }
        let raw = match env.convert_byte_array(ip_packet) {
            Ok(b) => b,
            Err(_) => return std::ptr::null_mut(),
        };
        let handle = unsafe { &*(ptr as *const Handle) };
        let mut sess = match handle.session.lock() {
            Ok(s) => s,
            Err(_) => return std::ptr::null_mut(),
        };
        match sess.encapsulate_ip(&raw) {
            Some(bytes) => env
                .byte_array_from_slice(&bytes)
                .map(|a| a.into_raw())
                .unwrap_or(std::ptr::null_mut()),
            None => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_wolremote_WolVpnService_nativeDecapsulate(
        env: JNIEnv,
        _class: JClass,
        ptr: jlong,
        udp_packet: JByteArray,
    ) -> jbyteArray {
        if ptr == 0 {
            return std::ptr::null_mut();
        }
        let raw = match env.convert_byte_array(udp_packet) {
            Ok(b) => b,
            Err(_) => return std::ptr::null_mut(),
        };
        let handle = unsafe { &*(ptr as *const Handle) };
        let mut sess = match handle.session.lock() {
            Ok(s) => s,
            Err(_) => return std::ptr::null_mut(),
        };
        let out = match sess.decapsulate_udp(&raw) {
            DecapAction::WriteToTunnel(b) => {
                let mut tagged = Vec::with_capacity(b.len() + 1);
                tagged.push(1u8); // 1 = IP packet -> TUN
                tagged.extend_from_slice(&b);
                tagged
            }
            DecapAction::WriteToNetwork(b) => {
                let mut tagged = Vec::with_capacity(b.len() + 1);
                tagged.push(2u8); // 2 = WireGuard response -> UDP
                tagged.extend_from_slice(&b);
                tagged
            }
            DecapAction::Nothing => return std::ptr::null_mut(),
        };
        env.byte_array_from_slice(&out)
            .map(|a| a.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_wolremote_WolVpnService_nativeUpdateTimers(
        env: JNIEnv,
        _class: JClass,
        ptr: jlong,
    ) -> jbyteArray {
        if ptr == 0 {
            return std::ptr::null_mut();
        }
        let handle = unsafe { &*(ptr as *const Handle) };
        let mut sess = match handle.session.lock() {
            Ok(s) => s,
            Err(_) => return std::ptr::null_mut(),
        };
        match sess.update_timers() {
            Some(bytes) => env
                .byte_array_from_slice(&bytes)
                .map(|a| a.into_raw())
                .unwrap_or(std::ptr::null_mut()),
            None => std::ptr::null_mut(),
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_wolremote_WolVpnService_nativeDestroy(
        _env: JNIEnv,
        _class: JClass,
        ptr: jlong,
    ) {
        if ptr != 0 {
            unsafe {
                drop(Box::from_raw(ptr as *mut Handle));
            }
        }
    }
}
