//! Paired devices, and connecting the ones that have sound.
//!
//! Windows has no call for "connect this device". A keyboard, a mouse or a phone is connected by Windows or by itself.
//! Headphones and speakers have a driver for their sound, though, and that one can be asked to connect and to
//! disconnect. The settings of Windows do the same.
use crate::audio::enumerator;
use crate::util::take;
use windows::core::*;
use windows::Devices::Bluetooth::*;
use windows::Devices::Enumeration::*;
use windows::Foundation::{IPropertyValue, IReference};
use windows::Win32::Devices::Properties::DEVPKEY_Device_ContainerId;
use windows::Win32::Foundation::{E_INVALIDARG, PROPERTYKEY};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToGUID;
use windows::Win32::System::Com::*;

/// For its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    Headphones,
    Speaker,
    Keyboard,
    Mouse,
    Phone,
    Gamepad,
    #[default]
    Other,
}
impl Kind {
    /// From what Windows calls it: `Audio.Headphone`, `Input.Mouse`…
    fn of(category: &str) -> Kind {
        let c = category.to_ascii_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| c.contains(w));
        match () {
            _ if has(&["headphone", "headset", "earbud", "hearing", "handsfree", "hands-free"]) => Kind::Headphones,
            _ if has(&["speaker", "soundbar", "loudspeaker"]) => Kind::Speaker,
            _ if has(&["keyboard"]) => Kind::Keyboard,
            _ if has(&["mouse", "trackball", "touchpad", "pointing"]) => Kind::Mouse,
            _ if has(&["phone"]) => Kind::Phone,
            _ if has(&["gaming", "gamepad", "joystick", "controller"]) => Kind::Gamepad,
            _ => Kind::Other,
        }
    }
    /// Many devices say nothing useful, or the wrong thing: a soundbar passes for headphones. A name that is plain wins.
    fn or_name(self, name: &str) -> Kind {
        let bar = name.split(|c: char| !c.is_alphanumeric()).any(|w| w.eq_ignore_ascii_case("bar"));
        match Kind::of(name) {
            Kind::Other if bar => Kind::Speaker,
            Kind::Other => self,
            k => k,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Device {
    /// What Windows files all parts of one device under; 0 if it does not say.
    pub id: u128,
    pub name: String,
    pub kind: Kind,
    pub connected: bool,
    pub battery: Option<u8>,
    /// It has sound, so it can be connected and disconnected from here.
    pub sound: bool,
}

/// One input or output of a Bluetooth device. Headphones have several: for music, for calls, the microphone.
#[derive(Clone, Debug, PartialEq)]
struct Line {
    device: u128,
    /// `None`: switched off in the sound settings, so it does not tell.
    on: Option<bool>,
    /// The driver behind it.
    driver: String,
}

fn is_bluetooth(driver: &str) -> bool {
    // `{2}.\\?\bthenum#{0000110b-…` for music, `{2}.\\?\bthhfenum#…` for calls.
    driver.to_ascii_lowercase().contains(r"\\?\bth")
}

fn lines() -> Result<Vec<Line>> {
    unsafe {
        // All of them: what is not connected counts as unplugged.
        let all = enumerator()?.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
        let line = |i| -> Result<Line> {
            let d = all.Item(i)?;
            let t: IDeviceTopology = d.Activate(CLSCTX_ALL, None)?;
            let driver = take(t.GetConnector(0)?.GetDeviceIdConnectedTo()?);
            if !is_bluetooth(&driver) {
                return Err(E_INVALIDARG.into());
            }
            let key = PROPERTYKEY { fmtid: DEVPKEY_Device_ContainerId.fmtid, pid: DEVPKEY_Device_ContainerId.pid };
            let device = PropVariantToGUID(&d.OpenPropertyStore(STGM_READ)?.GetValue(&key)?)?.to_u128();
            let on = match d.GetState()? {
                DEVICE_STATE_ACTIVE => Some(true),
                DEVICE_STATE_DISABLED => None,
                _ => Some(false),
            };
            Ok(Line { device, on, driver })
        };
        Ok((0..all.GetCount()?).filter_map(|i| line(i).ok()).collect())
    }
}

/// Is a device with sound connected? The radio link stays up for seconds after the sound has gone, and comes before it,
/// so the sound is what counts.
fn connected<'a>(lines: impl Iterator<Item = &'a Line>, link: bool) -> bool {
    let told: Vec<bool> = lines.filter_map(|l| l.on).collect();
    if told.is_empty() {
        link
    } else {
        told.contains(&true)
    }
}

pub fn paired() -> Vec<Device> {
    const CONNECTED: &HSTRING = h!("System.Devices.Aep.IsConnected");
    const CONTAINER: &HSTRING = h!("System.Devices.Aep.ContainerId");
    const CATEGORY: &HSTRING = h!("System.Devices.Aep.Category");
    const BATTERY: &HSTRING = h!("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");
    let ask = |selector: Result<HSTRING>| -> Result<Vec<Device>> {
        let props: windows_collections::IIterable<HSTRING> = vec![CONNECTED.clone(), CONTAINER.clone(), CATEGORY.clone()].into();
        let all = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector?, &props)?.join()?;
        Ok(all
            .into_iter()
            .filter_map(|d| {
                let p = d.Properties().ok()?;
                let connected = p.Lookup(CONNECTED).ok().and_then(|v| v.cast::<IReference<bool>>().ok()?.Value().ok()).unwrap_or(false);
                let id = p.Lookup(CONTAINER).ok().and_then(|v| v.cast::<IReference<GUID>>().ok()?.Value().ok()).map_or(0, |g| g.to_u128());
                let mut words = Array::<HSTRING>::new();
                let _ = p.Lookup(CATEGORY).and_then(|v| v.cast::<IPropertyValue>()?.GetStringArray(&mut words));
                let kind = Kind::of(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>().join(" "));
                let name = d.Name().ok()?.to_string();
                Some(Device { id, kind: kind.or_name(&name), name, connected, ..Default::default() })
            })
            .collect())
    };
    let mut out = ask(BluetoothDevice::GetDeviceSelectorFromPairingState(true)).unwrap_or_default();
    for d in ask(BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)).unwrap_or_default() {
        match out.iter_mut().find(|o| o.name == d.name) {
            Some(o) => o.connected |= d.connected,
            None => out.push(d),
        }
    }
    let lines = lines().unwrap_or_default();
    for d in out.iter_mut().filter(|d| d.id != 0) {
        d.sound = lines.iter().any(|l| l.device == d.id);
        if d.sound {
            if d.kind == Kind::Other {
                d.kind = Kind::Speaker;
            }
            d.connected = connected(lines.iter().filter(|l| l.device == d.id), d.connected);
        }
    }
    // Battery levels hang on a driver-level device with a similar name.
    if out.iter().any(|d| d.connected) {
        let levels = || -> Result<Vec<(String, u8)>> {
            let props: windows_collections::IIterable<HSTRING> = vec![BATTERY.clone()].into();
            let all = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(h!("System.Devices.DeviceInstanceId:~<\"BTH\""), &props, DeviceInformationKind::Device)?.join()?;
            Ok(all
                .into_iter()
                .filter_map(|d| {
                    let v = d.Properties().ok()?.Lookup(BATTERY).ok()?.cast::<IReference<u8>>().ok()?.Value().ok()?;
                    Some((d.Name().ok()?.to_string(), v))
                })
                .collect())
        };
        for (name, v) in levels().unwrap_or_default() {
            if let Some(d) = out.iter_mut().find(|d| d.connected && name.starts_with(&d.name)) {
                d.battery = Some(v.min(100));
            }
        }
    }
    out.retain(|d| !d.name.is_empty());
    out.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    out
}

/// Ask the drivers of a device to connect or disconnect. They answer at once, and it happens in the seconds after that,
/// or not, if the device is off or out of reach. `false`: there was nobody to ask.
pub fn join(device: u128, on: bool) -> bool {
    let mut drivers: Vec<String> = lines().unwrap_or_default().into_iter().filter(|l| l.device == device).map(|l| l.driver).collect();
    drivers.sort();
    drivers.dedup();
    let ask = |driver: &String| -> Result<()> {
        unsafe {
            let c: IKsControl = enumerator()?.GetDevice(&HSTRING::from(driver))?.Activate(CLSCTX_ALL, None)?;
            let what = if on { KSPROPERTY_ONESHOT_RECONNECT } else { KSPROPERTY_ONESHOT_DISCONNECT };
            let id = KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: what.0 as u32, Flags: KSPROPERTY_TYPE_GET };
            let p = KSIDENTIFIER { Anonymous: KSIDENTIFIER_0 { Anonymous: id } };
            c.KsProperty(&p, size_of_val(&p) as u32, std::ptr::null_mut(), 0, &mut 0)
        }
    };
    // Every one of them, also after the first has agreed.
    drivers.iter().filter(|d| ask(d).is_ok()).count() > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_sound_decides_whether_it_is_connected() {
        let line = |on| Line { device: 1, on, driver: String::new() };
        let is = |on: &[Option<bool>], link| connected(on.iter().map(|o| line(*o)).collect::<Vec<_>>().iter(), link);
        assert!(is(&[Some(false), Some(true)], false), "calls are off, music is on");
        assert!(!is(&[Some(false), Some(false)], true), "the link outlives the sound");
        assert!(!is(&[None, Some(false)], true));
        assert!(is(&[None], true) && !is(&[None], false), "switched off in Windows, so only the link tells");
    }
    #[test]
    fn what_a_device_is() {
        let kind = |category, name| Kind::of(category).or_name(name);
        assert_eq!(kind("Communication.Headset.Bluetooth", "WH-1000XM4"), Kind::Headphones);
        assert_eq!(kind("Audio.Headphone", "Aavante Bar 950"), Kind::Speaker);
        assert_eq!((kind("Unknown", "Anna’sEarbuds"), kind("Other", "Barbara 7")), (Kind::Headphones, Kind::Other));
        assert_eq!((kind("Input.Mouse", "MX 3"), kind("", "Gaming keyboard"), kind("Communication.Phone.Cell", "")), (Kind::Mouse, Kind::Keyboard, Kind::Phone));
    }
    #[test]
    fn bluetooth_drivers() {
        assert!(is_bluetooth(r"{2}.\\?\bthenum#{0000110b-0000-1000-8000-00805f9b34fb}_vid&1#7&2&0&0011_c0#{6994ad04}\stereo"));
        assert!(is_bluetooth(r"{2}.\\?\BTHHFENUM#bthhfpaudio#8&1&0&97#{6994ad04}\wave"));
        assert!(!is_bluetooth(r"{2}.\\?\hdaudio#func_01&ven_10ec#4&1&0&0001#{6994ad04}\ebth") && !is_bluetooth(""));
    }
}
