//! Whether a screen of this device can show HDR, asked of whoever knows: Windows and Android say
//! it themselves, on Linux the monitor's own description (its EDID) does.

/// Whether one of the screens connected now can show HDR, even if it is switched off in the
/// system; `None` when it cannot be told.
#[must_use]
pub fn hdr() -> Option<bool> {
    // For trying the interface on a screen of the other kind.
    if let Ok(v) = std::env::var("KROMA_SCHERMO_HDR") {
        return Some(v == "1");
    }
    #[cfg(target_os = "android")]
    {
        kroma_android::schermo_hdr()
    }
    #[cfg(target_os = "linux")]
    {
        linux::hdr()
    }
    #[cfg(windows)]
    {
        windows::hdr()
    }
    #[cfg(not(any(target_os = "android", target_os = "linux", windows)))]
    {
        None
    }
}

/// Whether the monitor with this EDID takes HDR10's light curve (PQ): its "HDR static metadata"
/// block says so (CTA-861.3), in a CTA-861 extension or inside a DisplayID one.
#[cfg(any(target_os = "linux", test))]
fn edid_hdr(edid: &[u8]) -> bool {
    /// The data blocks of CTA-861: a byte with the kind and the length, then that many.
    fn blocchi(mut b: &[u8]) -> bool {
        const ESTESO: u8 = 7;
        const METADATI_HDR: u8 = 6;
        const PQ: u8 = 1 << 2;
        while let Some((&t, resto)) = b.split_first() {
            let Some((dati, dopo)) = resto.split_at_checked(usize::from(t & 31)) else {
                return false;
            };
            if t >> 5 == ESTESO && matches!(dati, [METADATI_HDR, curve, ..] if curve & PQ != 0) {
                return true;
            }
            b = dopo;
        }
        false
    }
    edid.as_chunks::<128>()
        .0
        .iter()
        .skip(1)
        .any(|e| match e[0] {
            // CTA-861: the data blocks end where the timings begin.
            0x02 => blocchi(e.get(4..usize::from(e[2])).unwrap_or_default()),
            // DisplayID: a section of blocks, one of which may hold those of CTA-861.
            0x70 => {
                let mut b = e.get(5..5 + usize::from(e[2])).unwrap_or_default();
                while let [tipo, _, lungo, resto @ ..] = b {
                    let Some((dati, dopo)) = resto.split_at_checked(usize::from(*lungo)) else {
                        return false;
                    };
                    if *tipo == 0x81 && blocchi(dati) {
                        return true;
                    }
                    b = dopo;
                }
                false
            }
            _ => false,
        })
}

#[cfg(target_os = "linux")]
mod linux {
    /// The monitors the kernel sees. X11 has no HDR, whatever the monitor is.
    pub fn hdr() -> Option<bool> {
        if std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty()) {
            return Some(false);
        }
        let mut letti = 0;
        for d in std::fs::read_dir("/sys/class/drm").ok()?.flatten() {
            // Empty when nothing is connected there.
            let Ok(b) = std::fs::read(d.path().join("edid")) else {
                continue;
            };
            if super::edid_hdr(&b) {
                return Some(true);
            }
            letti += i32::from(!b.is_empty());
        }
        (letti > 0).then_some(false)
    }
}

#[cfg(windows)]
mod windows {
    #![allow(unsafe_code)] // Win32.
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_HEADER,
        DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    };
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;

    /// What `DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO` says: the monitor can do it, switched on or
    /// not. Wide colour without HDR (Auto Color Management) is told by the third bit.
    fn puo(segni: u32) -> bool {
        segni & 0b001 != 0 && segni & 0b100 == 0
    }

    /// The monitors in use.
    pub fn hdr() -> Option<bool> {
        let (mut n, mut m) = (0u32, 0u32);
        // SAFETY: two counts to write; nothing else is passed.
        if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut m) }
            != ERROR_SUCCESS
        {
            return None;
        }
        let mut vie = vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize];
        let mut modi = vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize];
        // SAFETY: the arrays are as long as the counts say, and Windows writes at most that much.
        // The topology must be null with `QDC_ONLY_ACTIVE_PATHS`.
        let r = unsafe {
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut n,
                vie.as_mut_ptr(),
                &mut m,
                modi.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        if r != ERROR_SUCCESS {
            return None;
        }
        vie.truncate(n as usize);
        let mut letti = 0;
        for v in &vie {
            let mut c = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                    adapterId: v.targetInfo.adapterId,
                    id: v.targetInfo.id,
                },
                ..Default::default()
            };
            // SAFETY: the header says the type and size of `c`, and the pointer is to all of it.
            let r = unsafe {
                DisplayConfigGetDeviceInfo((&raw mut c).cast::<DISPLAYCONFIG_DEVICE_INFO_HEADER>())
            };
            if r != 0 {
                continue;
            }
            // SAFETY: the union is a bit field and the same 32 bits as a number.
            if puo(unsafe { c.Anonymous.value }) {
                return Some(true);
            }
            letti += 1;
        }
        (letti > 0).then_some(false)
    }

    #[cfg(test)]
    mod prove {
        #[test]
        fn wide_colour_alone_is_not_hdr() {
            assert!(super::puo(0b001) && super::puo(0b011));
            assert!(!super::puo(0) && !super::puo(0b111));
            // Whatever the machine has, asking does no harm.
            let _ = super::hdr();
        }
    }
}

#[cfg(test)]
mod prove {
    use super::edid_hdr;

    /// A monitor's description with one extension holding `dati`.
    fn edid(ext: &[u8]) -> Vec<u8> {
        let mut b = vec![0; 256];
        b[126] = 1;
        b[128..128 + ext.len()].copy_from_slice(ext);
        b
    }

    #[test]
    fn the_monitor_says_whether_it_is_hdr() {
        // Video, then HDR static metadata: SDR, PQ and HLG curves.
        let si = [0x02, 3, 11, 0, 0x42, 16, 31, 0xe3, 0x06, 0b1101, 1];
        assert!(edid_hdr(&edid(&si)));
        // The same block with the SDR curve alone, and a monitor without it.
        let mut no = si;
        no[9] = 1;
        assert!(!edid_hdr(&edid(&no)));
        assert!(!edid_hdr(&edid(&[0x02, 3, 7, 0, 0x42, 16, 31])));
        // Inside DisplayID.
        let id = [0x70, 0x20, 7, 0, 0, 0x81, 0, 4, 0xe3, 0x06, 0b0100, 1];
        assert!(edid_hdr(&edid(&id)));
        // Cut short or senseless, it is no HDR and no crash.
        assert!(!edid_hdr(&[]) && !edid_hdr(&si));
        for i in 0..=255u8 {
            let _ = edid_hdr(&vec![i; 384]);
        }
    }
}
