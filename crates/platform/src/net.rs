//! Connection, Wi-Fi networks, Bluetooth.
use crate::{bluetooth, Post};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Devices::Radios::*;
use windows::Networking::Connectivity::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WiFi::*;

/// How a network is protected, as far as joining it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Guard {
    #[default]
    Open,
    /// Encrypted, but everybody may join.
    Owe,
    Wpa,
    Wpa2,
    Wpa3,
    /// With a user name, a certificate or something very old: only the settings of Windows can set that up.
    Other,
}
impl Guard {
    fn of(secure: bool, auth: DOT11_AUTH_ALGORITHM) -> Guard {
        match auth {
            DOT11_AUTH_ALGO_OWE => Guard::Owe,
            _ if !secure => Guard::Open,
            DOT11_AUTH_ALGO_WPA_PSK => Guard::Wpa,
            DOT11_AUTH_ALGO_RSNA_PSK => Guard::Wpa2,
            DOT11_AUTH_ALGO_WPA3_SAE => Guard::Wpa3,
            _ => Guard::Other,
        }
    }
    pub fn password(self) -> bool {
        matches!(self, Guard::Wpa | Guard::Wpa2 | Guard::Wpa3)
    }
}
/// Why it did not work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Password,
    /// Not in reach any more.
    Gone,
    Unknown,
    /// Disconnecting did not work.
    Stays,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Wifi {
    pub ssid: String,
    /// 0–100.
    pub signal: u32,
    pub guard: Guard,
    pub known: bool,
    pub connected: bool,
    /// What Windows calls it; not always the name of the network.
    pub profile: String,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Net {
    pub online: bool,
    /// Name of the connection; the network's name on Wi-Fi.
    pub name: String,
    pub wireless: bool,
    /// 0–4.
    pub bars: u8,
    /// `None`: this computer has no such radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub networks: Vec<Wifi>,
    /// Windows wants the location permission before it lists networks.
    pub blocked: bool,
    /// The network that is being joined (`true`) or left.
    pub joining: Option<(String, bool)>,
    /// The one where that did not work last time.
    pub failed: Option<(String, Why)>,
    pub devices: Vec<bluetooth::Device>,
    /// The device that is being connected (`true`) or disconnected.
    pub busy: Option<(u128, bool)>,
    /// The one where that did not work a moment ago.
    pub refused: Option<(u128, bool)>,
}
#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    /// Look around for networks and devices.
    Scan,
    /// See which devices are there, without a search for networks.
    Devices,
    /// Connect a device, or disconnect it.
    Join(u128, bool),
    /// See whether that has worked; so many looks are left.
    Joined(u128, bool, u8),
    /// Enough has been said about what did not work.
    Settle,
    WifiPower(bool),
    BluetoothPower(bool),
    Connect(String, Option<String>),
    Disconnect,
    /// Windows is done joining a network; 0 if that worked.
    Linked(String, u32),
    /// One attempt has failed. Windows may make another.
    Missed(String, u32),
    /// A network has been left.
    Unlinked(String),
    /// Windows has finished looking around.
    Seen,
    /// The answer to this request should have come by now.
    Overdue(u32),
}

fn radio(kind: RadioKind) -> Option<Radio> {
    Radio::GetRadiosAsync().ok()?.join().ok()?.into_iter().find(|r| r.Kind().is_ok_and(|k| k == kind))
}
fn power(kind: RadioKind, on: bool) {
    let _ = Radio::RequestAccessAsync().and_then(|a| a.join());
    if let Some(r) = radio(kind) {
        let _ = r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|a| a.join());
    }
}

fn status(n: &mut Net) {
    (n.online, n.name, n.wireless, n.bars) = (false, String::new(), false, 0);
    let Ok(p) = NetworkInformation::GetInternetConnectionProfile() else { return };
    n.online = p.GetNetworkConnectivityLevel().is_ok_and(|l| l == NetworkConnectivityLevel::InternetAccess);
    n.wireless = p.IsWlanConnectionProfile().unwrap_or(false);
    n.name = p.ProfileName().map(|s| s.to_string()).unwrap_or_default();
    n.bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4).min(4);
}

struct Wlan {
    handle: HANDLE,
    interface: GUID,
}
impl Wlan {
    fn open() -> Option<Wlan> {
        unsafe {
            let (mut v, mut h) = (0, HANDLE::default());
            if WlanOpenHandle(2, None, &mut v, &mut h) != 0 {
                return None;
            }
            let mut l = std::ptr::null_mut();
            let mut w = Wlan { handle: h, interface: GUID::zeroed() };
            if WlanEnumInterfaces(h, None, &mut l) != 0 || l.is_null() {
                return None;
            }
            let found = (*l).dwNumberOfItems > 0;
            if found {
                w.interface = (*l).InterfaceInfo[0].InterfaceGuid;
            }
            WlanFreeMemory(l as _);
            found.then_some(w)
        }
    }
    /// What the adapter is doing, and the network it is connected to.
    fn now(&self) -> (WLAN_INTERFACE_STATE, Option<String>) {
        unsafe {
            let (mut size, mut p) = (0, std::ptr::null_mut());
            let r = WlanQueryInterface(self.handle, &self.interface, wlan_intf_opcode_current_connection, None, &mut size, &mut p, None);
            if r != 0 || p.is_null() {
                return (wlan_interface_state_disconnected, None);
            }
            let c = &*(p as *const WLAN_CONNECTION_ATTRIBUTES);
            let state = c.isState;
            let on = (state == wlan_interface_state_connected).then(|| ssid(&c.wlanAssociationAttributes.dot11Ssid));
            WlanFreeMemory(p);
            (state, on)
        }
    }
    fn list(&self) -> std::result::Result<Vec<Wifi>, u32> {
        let on = self.now().1;
        unsafe {
            let mut l = std::ptr::null_mut();
            let r = WlanGetAvailableNetworkList(self.handle, &self.interface, 0, None, &mut l);
            if r != 0 || l.is_null() {
                return Err(r);
            }
            let found = std::slice::from_raw_parts((*l).Network.as_ptr(), (*l).dwNumberOfItems as usize).iter().map(|n| {
                let ssid = ssid(&n.dot11Ssid);
                Wifi {
                    signal: n.wlanSignalQuality,
                    guard: Guard::of(n.bSecurityEnabled.as_bool(), n.dot11DefaultAuthAlgorithm),
                    known: n.dwFlags & 2 != 0,
                    // The list itself is behind for a while after a change.
                    connected: on.as_ref() == Some(&ssid),
                    profile: crate::util::text(&n.strProfileName),
                    ssid,
                }
            });
            let out = tidy(found);
            WlanFreeMemory(l as _);
            Ok(out)
        }
    }
    fn save(&self, xml: &str, replace: bool) -> std::result::Result<(), Why> {
        let mut why = 0;
        match unsafe { WlanSetProfile(self.handle, &self.interface, 0, &HSTRING::from(xml), None, replace, None, &mut why) } {
            0 => Ok(()),
            _ if (WLAN_REASON_CODE_MSMSEC_PROFILE_INVALID_KEY_INDEX..=WLAN_REASON_CODE_MSMSEC_PROFILE_PSK_LENGTH).contains(&why) || why == WLAN_REASON_CODE_MSMSEC_PROFILE_KEYMATERIAL_CHAR => {
                Err(Why::Password)
            }
            _ => Err(Why::Unknown),
        }
    }
    /// What Windows has saved about a network. The password in it stays encrypted.
    fn saved(&self, profile: &str) -> Option<String> {
        unsafe {
            let mut p = PWSTR::null();
            if WlanGetProfile(self.handle, &self.interface, &HSTRING::from(profile), None, &mut p, None, None) != 0 || p.is_null() {
                return None;
            }
            let s = p.to_string().ok();
            WlanFreeMemory(p.0 as _);
            s
        }
    }
    /// Ask Windows to join a network. A new password comes back as a `Trial`.
    fn connect(&self, ssid: &str, password: Option<&str>) -> std::result::Result<Option<Trial>, Why> {
        let list = self.list().map_err(|_| Why::Unknown)?;
        // Gone since the list was shown.
        let w = list.iter().find(|w| w.ssid == ssid).ok_or(Why::Gone)?;
        let name = if w.profile.is_empty() { ssid } else { &w.profile };
        let mut trial = None;
        match password {
            Some(p) => {
                let t = Trial { profile: name.into(), ssid: ssid.into(), before: self.saved(name) };
                self.save(&profile(name, ssid, w.guard, p), true)?;
                trial = Some(t);
            }
            None if w.known => {}
            None if w.guard.password() => return Err(Why::Password),
            None => self.save(&profile(name, ssid, w.guard, ""), false)?,
        }
        let name = HSTRING::from(name);
        let c = WLAN_CONNECTION_PARAMETERS { wlanConnectionMode: wlan_connection_mode_profile, strProfile: PCWSTR(name.as_ptr()), dot11BssType: dot11_BSS_type_any, ..Default::default() };
        if unsafe { WlanConnect(self.handle, &self.interface, &c, None) } != 0 {
            self.undo(trial);
            return Err(Why::Unknown);
        }
        Ok(trial)
    }
    /// A password that did not work must not stay, or nobody would be asked for the right one.
    fn undo(&self, trial: Option<Trial>) {
        let Some(t) = trial else { return };
        match t.before {
            Some(xml) => drop(self.save(&xml, true)),
            None => unsafe {
                WlanDeleteProfile(self.handle, &self.interface, &HSTRING::from(t.profile), None);
            },
        }
    }
}
/// A password that has not worked yet.
struct Trial {
    profile: String,
    ssid: String,
    /// What was saved for this network until now.
    before: Option<String>,
}
fn ssid(s: &DOT11_SSID) -> String {
    String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(32)]).into_owned()
}
/// One entry for every name, in an order that does not change with the signal: what jumps cannot be clicked.
fn tidy(found: impl Iterator<Item = Wifi>) -> Vec<Wifi> {
    let mut out: Vec<Wifi> = vec![];
    for w in found.filter(|w| !w.ssid.is_empty()) {
        match out.iter_mut().find(|o| o.ssid == w.ssid) {
            Some(o) => {
                o.signal = o.signal.max(w.signal);
                // Two different ones can have the same name. The saved one counts, then the one with a password.
                if (w.known, w.guard.password()) > (o.known, o.guard.password()) {
                    o.guard = w.guard;
                }
                o.known |= w.known;
                if o.profile.is_empty() {
                    o.profile = w.profile;
                }
                o.connected |= w.connected;
            }
            None => out.push(w),
        }
    }
    sort(&mut out);
    out
}
fn sort(l: &mut [Wifi]) {
    l.sort_by_cached_key(|w| (!w.known, w.ssid.to_lowercase(), w.ssid.clone()));
}
/// What Windows says about a failure, in a word. `typed`: with a password that was new.
fn why(reason: u32, typed: bool) -> Why {
    match reason {
        WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE | WLAN_REASON_CODE_NOT_VISIBLE | WLAN_REASON_CODE_NO_VISIBLE_AP => Why::Gone,
        WLAN_REASON_CODE_USER_CANCELLED | WLAN_REASON_CODE_MSMSEC_CANCELLED => Why::Unknown,
        WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED | WLAN_REASON_CODE_MSMSEC_KEY_START_TIMEOUT | WLAN_REASON_CODE_MSMSEC_KEY_SUCCESS_TIMEOUT => Why::Password,
        _ if typed => Why::Password,
        _ => Why::Unknown,
    }
}
/// Have Windows tell at once what happens to the Wi-Fi.
#[allow(non_upper_case_globals)]
fn listen(tx: &Sender<Cmd>) {
    unsafe extern "system" fn heard(d: *mut L2_NOTIFICATION_DATA, tx: *mut core::ffi::c_void) {
        let (d, tx) = unsafe { (&*d, &*(tx as *const Sender<Cmd>)) };
        if d.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM {
            return;
        }
        let about = || {
            let enough = d.dwDataSize as usize >= std::mem::offset_of!(WLAN_CONNECTION_NOTIFICATION_DATA, strProfileXml) && !d.pData.is_null();
            enough.then(|| unsafe {
                let c = &*(d.pData as *const WLAN_CONNECTION_NOTIFICATION_DATA);
                (ssid(&c.dot11Ssid), c.wlanReasonCode)
            })
        };
        let cmd = match WLAN_NOTIFICATION_ACM(d.NotificationCode as i32) {
            wlan_notification_acm_connection_complete => about().map(|(s, r)| Cmd::Linked(s, r)),
            wlan_notification_acm_connection_attempt_fail => about().map(|(s, r)| Cmd::Missed(s, r)),
            wlan_notification_acm_disconnected => about().map(|(s, _)| Cmd::Unlinked(s)),
            wlan_notification_acm_scan_complete => Some(Cmd::Seen),
            _ => None,
        };
        if let Some(c) = cmd {
            let _ = tx.send(c);
        }
    }
    unsafe {
        let (mut v, mut h) = (0, HANDLE::default());
        if WlanOpenHandle(2, None, &mut v, &mut h) == 0 {
            // Both live as long as the program.
            let tx = Box::into_raw(Box::new(tx.clone()));
            WlanRegisterNotification(h, WLAN_NOTIFICATION_SOURCE_ACM, true, Some(heard), Some(tx as _), None, None);
        }
    }
}
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.handle, None);
        }
    }
}
fn profile(name: &str, ssid: &str, guard: Guard, password: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let (auth, cipher) = match guard {
        Guard::Open | Guard::Other => ("open", "none"),
        Guard::Owe => ("OWE", "AES"),
        Guard::Wpa => ("WPAPSK", "TKIP"),
        Guard::Wpa2 => ("WPA2PSK", "AES"),
        Guard::Wpa3 => ("WPA3SAE", "AES"),
    };
    let key = if guard.password() { format!("<sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>", esc(password)) } else { String::new() };
    let security = format!("<authEncryption><authentication>{auth}</authentication><encryption>{cipher}</encryption><useOneX>false</useOneX></authEncryption>{key}");
    // Anybody can put up an open network with the same name, so those are never joined unasked.
    let mode = if guard.password() { "auto" } else { "manual" };
    let (name, ssid) = (esc(name), esc(ssid));
    format!("<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{name}</name><SSIDConfig><SSID><name>{ssid}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>{mode}</connectionMode><MSM><security>{security}</security></MSM></WLANProfile>")
}

pub fn start(post: Post<Net>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("network", move || {
        let send = own.clone();
        let _ = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| {
            let _ = send.send(Cmd::Refresh);
            Ok(())
        }));
        for kind in [RadioKind::WiFi, RadioKind::Bluetooth] {
            if let Some(r) = radio(kind) {
                let send = own.clone();
                let _ = r.StateChanged(&windows::Foundation::TypedEventHandler::new(move |_, _| {
                    let _ = send.send(Cmd::Refresh);
                    Ok(())
                }));
                // Keep it: the event dies with the object.
                std::mem::forget(r);
            }
        }
        listen(&own);
        let mut net = Net::default();
        // The request that is under way: its number, since when, a password on trial, what Windows said last.
        let (mut turn, mut since, mut trial, mut said) = (0u32, Instant::now(), None::<Trial>, 0);
        // Until when somebody is looking at the list of networks.
        let mut watched = Instant::now();
        let mut last = None;
        let mut cmd = Cmd::Refresh;
        loop {
            let scan = matches!(cmd, Cmd::Scan);
            let mut look = matches!(cmd, Cmd::Scan | Cmd::Devices | Cmd::Join(..) | Cmd::Joined(..));
            let mut waiting = None;
            let mut list = scan;
            match cmd {
                Cmd::Scan => watched = Instant::now() + Duration::from_secs(15),
                Cmd::Seen => list = watched > Instant::now(),
                Cmd::WifiPower(on) => {
                    power(RadioKind::WiFi, on);
                    // The switch has moved already, also if Windows refuses.
                    last = None;
                    if on {
                        // The adapter needs a moment before it can look around.
                        later(&own, 1000, Cmd::Scan);
                        later(&own, 3500, Cmd::Scan);
                    }
                }
                Cmd::BluetoothPower(on) => {
                    power(RadioKind::Bluetooth, on);
                    last = None;
                }
                Cmd::Connect(ssid, pw) => {
                    last = None;
                    // Asking again would make Windows start all over.
                    if pw.is_some() || net.joining.as_ref() != Some(&(ssid.clone(), true)) {
                        list = true;
                        turn += 1;
                        (net.joining, net.failed, since, said) = (None, None, Instant::now(), 0);
                        let w = Wlan::open();
                        if let Some(w) = &w {
                            w.undo(trial.take());
                        }
                        if pw.is_some() || w.as_ref().is_none_or(|w| w.now().1.as_ref() != Some(&ssid)) {
                            match w.map_or(Err(Why::Unknown), |w| w.connect(&ssid, pw.as_deref())) {
                                Ok(t) => {
                                    (trial, net.joining) = (t, Some((ssid, true)));
                                    later(&own, 20_000, Cmd::Overdue(turn));
                                }
                                Err(e) => net.failed = Some((ssid, e)),
                            }
                        }
                    }
                }
                Cmd::Disconnect => {
                    last = None;
                    list = true;
                    if let Some(w) = Wlan::open() {
                        w.undo(trial.take());
                        turn += 1;
                        (net.joining, net.failed) = (None, None);
                        if let Some(ssid) = w.now().1 {
                            if unsafe { WlanDisconnect(w.handle, &w.interface, None) } == 0 {
                                net.joining = Some((ssid, false));
                                later(&own, 5000, Cmd::Overdue(turn));
                            } else {
                                net.failed = Some((ssid, Why::Stays));
                            }
                        }
                    }
                }
                Cmd::Linked(ssid, reason) => {
                    list = true;
                    if net.joining.as_ref() == Some(&(ssid.clone(), true)) {
                        net.joining = None;
                        let tried = trial.take();
                        if reason != 0 {
                            // The attempt before may have said it more plainly.
                            let e = if why(said, false) == Why::Password { Why::Password } else { why(reason, tried.is_some()) };
                            net.failed = Some((ssid, e));
                            if let Some(w) = Wlan::open() {
                                w.undo(tried);
                            }
                        }
                    }
                }
                Cmd::Missed(ssid, reason) => {
                    if net.joining.as_ref() == Some(&(ssid, true)) {
                        said = reason;
                        later(&own, 4000, Cmd::Overdue(turn));
                    }
                }
                Cmd::Unlinked(ssid) => {
                    list = true;
                    if net.joining.as_ref() == Some(&(ssid, false)) {
                        net.joining = None;
                    }
                }
                Cmd::Overdue(t) if t == turn && net.joining.is_some() => {
                    if let (Some(w), Some((ssid, on))) = (Wlan::open(), net.joining.clone()) {
                        let (state, here) = w.now();
                        let at_it = [wlan_interface_state_associating, wlan_interface_state_discovering, wlan_interface_state_authenticating].contains(&state);
                        if (here.as_ref() == Some(&ssid)) == on {
                            (net.joining, trial) = (None, None);
                        } else if on && at_it && since.elapsed() < Duration::from_secs(30) {
                            later(&own, 3000, Cmd::Overdue(t));
                        } else {
                            let tried = trial.take();
                            // Without a word from Windows the password is not to blame.
                            let e = if on { why(said, tried.is_some() && said != 0) } else { Why::Stays };
                            (net.joining, net.failed) = (None, Some((ssid, e)));
                            w.undo(tried);
                        }
                    } else {
                        net.joining = None;
                    }
                    list = true;
                }
                Cmd::Join(id, on) => {
                    (net.busy, net.refused) = (Some((id, on)), None);
                    // Whoever asked shows "connecting" already, so there has to be an answer, also when nothing changes.
                    last = None;
                    waiting = Some((id, on, if bluetooth::join(id, on) { 12 } else { 0 }));
                }
                // Another device may have been chosen in the meantime.
                Cmd::Joined(id, on, left) if net.busy == Some((id, on)) => waiting = Some((id, on, left)),
                Cmd::Settle => net.refused = None,
                _ => {}
            }
            status(&mut net);
            let on = |k| radio(k).map(|r| r.State().is_ok_and(|s| s == RadioState::On));
            let was = net.bluetooth;
            (net.wifi, net.bluetooth) = (on(RadioKind::WiFi), on(RadioKind::Bluetooth));
            look |= net.bluetooth != was;
            if net.wifi == Some(false) {
                if let Some(w) = Wlan::open().filter(|_| trial.is_some()) {
                    w.undo(trial.take());
                }
                (net.joining, net.failed) = (None, None);
                net.networks.clear();
            } else if list {
                if let Some(w) = Wlan::open() {
                    // Looking around disturbs joining.
                    if scan && net.joining.is_none() {
                        unsafe { WlanScan(w.handle, &w.interface, None, None, None) };
                    }
                    match w.list() {
                        Ok(mut l) => {
                            // Saved only to be tried out: it stays where it was clicked until it works.
                            for w in l.iter_mut().filter(|w| trial.as_ref().is_some_and(|t| t.before.is_none() && t.ssid == w.ssid)) {
                                w.known = false;
                            }
                            sort(&mut l);
                            // It has worked after all.
                            net.failed.take_if(|f| f.1 != Why::Stays && l.iter().any(|w| w.connected && w.ssid == f.0));
                            (net.networks, net.blocked) = (l, false);
                        }
                        Err(e) => net.blocked = e == ERROR_ACCESS_DENIED.0,
                    }
                }
            }
            if look {
                net.devices = if net.bluetooth == Some(true) { bluetooth::paired() } else { vec![] };
            }
            if let Some((id, on, left)) = waiting {
                let now = net.devices.iter().find(|d| d.id == id).map(|d| d.connected);
                if now == Some(on) {
                    net.busy = None;
                } else if left > 0 && now.is_some() {
                    later(&own, 800, Cmd::Joined(id, on, left - 1));
                } else {
                    (net.busy, net.refused) = (None, Some((id, on)));
                    later(&own, 10_000, Cmd::Settle);
                }
            }
            if last.as_ref() != Some(&net) {
                last = Some(net.clone());
                post(net.clone());
            }
            cmd = match rx.recv() {
                Ok(c) => c,
                Err(_) => break,
            };
        }
    });
    tx
}
fn later(tx: &Sender<Cmd>, ms: u64, c: Cmd) {
    let tx = tx.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        let _ = tx.send(c);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_break_the_profile() {
        let p = profile("a<b>&\"c 2", "a<b>&\"c", Guard::Wpa2, "p&<w");
        assert!(p.contains("<name>a&lt;b&gt;&amp;&quot;c 2</name>") && p.contains("<SSID><name>a&lt;b&gt;&amp;&quot;c</name>") && p.contains("<keyMaterial>p&amp;&lt;w</keyMaterial>"));
        let open = profile("open", "open", Guard::Open, "");
        assert!(!open.contains("sharedKey") && open.contains(">manual<") && p.contains(">auto<"));
    }
    #[test]
    fn every_network_gets_its_own_kind_of_profile() {
        assert!(profile("n", "n", Guard::Wpa3, "password").contains("WPA3SAE"));
        let owe = profile("n", "n", Guard::Owe, "");
        assert!(owe.contains("OWE") && !owe.contains("sharedKey"));
        assert_eq!(Guard::of(true, DOT11_AUTH_ALGO_OWE), Guard::Owe);
        assert_eq!(Guard::of(true, DOT11_AUTH_ALGO_WPA3_SAE), Guard::Wpa3);
        assert_eq!(Guard::of(false, DOT11_AUTH_ALGO_80211_OPEN), Guard::Open);
        // A password alone does not open one with user names.
        assert!(!Guard::of(true, DOT11_AUTH_ALGO_RSNA).password());
    }
    #[test]
    fn networks_do_not_change_places() {
        let w = |ssid: &str, signal, known, connected| Wifi { ssid: ssid.into(), signal, guard: Guard::Wpa2, known, connected, profile: String::new() };
        let names = |l: Vec<Wifi>| l.iter().map(|w| w.ssid.clone()).collect::<Vec<_>>();
        let one = tidy([w("b", 90, false, false), w("Home", 20, true, false), w("a", 10, false, false), w("", 99, false, false), w("Attic", 5, true, true)].into_iter());
        let two = tidy([w("a", 95, false, false), w("b", 5, false, false), w("Attic", 5, true, false), w("Home", 99, true, true)].into_iter());
        assert_eq!(names(one), ["Attic", "Home", "a", "b"]);
        assert_eq!(names(two), ["Attic", "Home", "a", "b"]);
    }
    #[test]
    fn one_entry_for_every_name() {
        let w = |signal, guard, known, connected| Wifi { ssid: "n".into(), signal, guard, known, connected, profile: if known { "n 2".into() } else { String::new() } };
        let l = tidy([w(40, Guard::Open, false, false), w(80, Guard::Wpa2, false, false), w(20, Guard::Wpa3, true, true)].into_iter());
        assert_eq!(l, [w(80, Guard::Wpa3, true, true)]);
    }
    #[test]
    fn a_password_is_blamed_only_when_it_is_likely() {
        assert_eq!(why(WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE, true), Why::Gone);
        assert_eq!(why(WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED, false), Why::Password);
        assert_eq!(why(WLAN_REASON_CODE_USER_CANCELLED, true), Why::Unknown);
        assert_eq!(why(1, false), Why::Unknown);
        assert_eq!(why(1, true), Why::Password);
    }
    /// Needs a computer with Wi-Fi. Only looks; nothing is joined or left.
    #[test]
    #[ignore]
    fn windows_answers() {
        let (tx, rx) = channel();
        listen(&tx);
        let w = Wlan::open().expect("Wi-Fi");
        let (state, on) = w.now();
        let l = w.list().expect("list");
        println!("state {} connected {} networks {} known {} marked {}", state.0, on.is_some(), l.len(), l.iter().filter(|w| w.known).count(), l.iter().filter(|w| w.connected).count());
        for w in &l {
            println!("{:?} signal {} saved {}", w.guard, w.signal, w.known && self::Wlan::open().unwrap().saved(&w.profile).is_some());
        }
        let t = Instant::now();
        assert_eq!(unsafe { WlanScan(w.handle, &w.interface, None, None, None) }, 0);
        let c = rx.recv_timeout(Duration::from_secs(10)).expect("an answer");
        assert!(matches!(c, Cmd::Seen));
        println!("looked around in {:?}", t.elapsed());
    }
}
