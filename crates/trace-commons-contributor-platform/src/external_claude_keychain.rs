//! Narrow Security/CoreFoundation ABI for explicit reads and no-data revisions.
//!
//! Every query that must not show a dialog carries both
//! `kSecUseAuthenticationUIFail` and an `LAContext` whose
//! `interactionNotAllowed` is set (`kSecUseAuthenticationContext`): the UI-fail
//! policy alone has been seen to let the legacy Allow/Deny prompt through.
//! Before a payload read without UI, the item's decrypt access list is
//! checked against this process's own code signature, and the read is skipped
//! unless some entry admits this process without a prompt.
//!
//! When it does not, and the access list instead admits `/usr/bin/security`
//! (on its signature and the `apple-tool:` partition), that tool reads the
//! payload. Claude Code writes its item through that tool, so the tool stays
//! admitted; an "Always Allow" given to this app is dropped from the item's
//! partition list at Claude Code's next token renewal, which otherwise
//! meant a keychain password dialog every few hours.
//!
//! The attributes-only query, no-UI context and access-list preflight
//! patterns are credited in ../CODEXBAR-NOTICE.
#![allow(unsafe_code, clippy::undocumented_unsafe_blocks)]
use std::ffi::{c_char, c_void};

type Ref = *const c_void;
const UTF8: u32 = 0x0800_0100;
const MAX_BYTES: isize = 1024 * 1024;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    #[cfg(test)]
    static kCFTypeArrayCallBacks: c_void;
    static kCFBooleanTrue: Ref;
    fn CFRelease(value: Ref);
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFDataGetTypeID() -> usize;
    fn CFDateGetTypeID() -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: Ref,
        value_callbacks: Ref,
    ) -> Ref;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    #[cfg(test)]
    fn CFArrayCreate(allocator: Ref, values: *const Ref, count: isize, callbacks: Ref) -> Ref;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFStringCreateWithBytes(
        allocator: Ref,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        external: u8,
    ) -> Ref;
    fn CFStringGetLength(value: Ref) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(value: Ref, output: *mut c_char, capacity: isize, encoding: u32) -> u8;
    fn CFDateGetAbsoluteTime(value: Ref) -> f64;
    fn CFDataGetLength(value: Ref) -> isize;
    fn CFDataGetBytePtr(value: Ref) -> *const u8;
    fn CFDataCreate(allocator: Ref, bytes: *const u8, length: isize) -> Ref;
    fn CFURLCreateFromFileSystemRepresentation(
        allocator: Ref,
        path: *const u8,
        length: isize,
        is_directory: u8,
    ) -> Ref;
    fn CFPropertyListCreateWithData(
        allocator: Ref,
        data: Ref,
        options: usize,
        format: *mut isize,
        error: *mut Ref,
    ) -> Ref;
}
#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecClass: Ref;
    static kSecClassGenericPassword: Ref;
    static kSecAttrService: Ref;
    static kSecAttrAccount: Ref;
    static kSecAttrCreationDate: Ref;
    static kSecAttrModificationDate: Ref;
    static kSecMatchLimit: Ref;
    static kSecMatchLimitAll: Ref;
    static kSecMatchLimitOne: Ref;
    static kSecReturnAttributes: Ref;
    static kSecReturnPersistentRef: Ref;
    static kSecValuePersistentRef: Ref;
    static kSecReturnData: Ref;
    static kSecMatchSearchList: Ref;
    static kSecUseAuthenticationUI: Ref;
    static kSecUseAuthenticationUIFail: Ref;
    static kSecUseAuthenticationContext: Ref;
    static kSecReturnRef: Ref;
    static kSecACLAuthorizationDecrypt: Ref;
    static kSecACLAuthorizationPartitionID: Ref;
    static kSecCodeInfoTeamIdentifier: Ref;
    static kSecCodeInfoUnique: Ref;
    fn SecItemCopyMatching(query: Ref, result: *mut Ref) -> i32;
    fn SecKeychainItemGetTypeID() -> usize;
    fn SecKeychainItemCopyAccess(item: Ref, access: *mut Ref) -> i32;
    fn SecAccessCopyMatchingACLList(access: Ref, authorization: Ref) -> Ref;
    fn SecACLCopyContents(
        acl: Ref,
        applications: *mut Ref,
        description: *mut Ref,
        prompt_selector: *mut u16,
    ) -> i32;
    fn SecCodeCopySelf(flags: u32, code: *mut Ref) -> i32;
    fn SecCodeCheckValidity(code: Ref, flags: u32, requirement: Ref) -> i32;
    fn SecStaticCodeCreateWithPath(path: Ref, flags: u32, code: *mut Ref) -> i32;
    fn SecStaticCodeCheckValidity(code: Ref, flags: u32, requirement: Ref) -> i32;
    fn SecCodeCopySigningInformation(code: Ref, flags: u32, information: *mut Ref) -> i32;
    fn SecRequirementCopyData(requirement: Ref, flags: u32, data: *mut Ref) -> i32;
}
#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Ref;
    fn sel_registerName(name: *const c_char) -> Ref;
    // Called only through a transmute to the exact signature of each message.
    fn objc_msgSend();
}
unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}
const RTLD_NOW: i32 = 0x2;
/// errSecCSReqFailed: the code ran its check to completion and does not
/// satisfy the requirement.
const REQUIREMENT_FAILED: i32 = -67050;
/// kSecCSBasicValidateOnly: check the signature against the requirement
/// without rehashing the executable or the bundle's resources.
const BASIC_VALIDATE_ONLY: u32 = (1 << 1) | (1 << 2);
/// kSecCSSigningInformation.
const SIGNING_INFORMATION: u32 = 1 << 1;

struct Owned(Ref);
impl Owned {
    fn new(value: Ref) -> Result<Self, &'static str> {
        if value.is_null() {
            Err("unavailable")
        } else {
            Ok(Self(value))
        }
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: Owned contains a non-null Create/Copy result.
        unsafe { CFRelease(self.0) };
    }
}
/// An `LAContext` with `interactionNotAllowed` set, released on drop. The
/// query dictionary retains it for as long as the query lives.
struct NoUiContext(Ref);
impl NoUiContext {
    fn new() -> Result<Self, &'static str> {
        use std::sync::OnceLock;
        static LOADED: OnceLock<bool> = OnceLock::new();
        let loaded = *LOADED.get_or_init(|| {
            // SAFETY: a constant system framework path; the handle is kept
            // for the life of the process.
            !unsafe {
                dlopen(
                    c"/System/Library/Frameworks/LocalAuthentication.framework/LocalAuthentication"
                        .as_ptr(),
                    RTLD_NOW,
                )
            }
            .is_null()
        });
        if !loaded {
            return Err("unavailable");
        }
        // SAFETY: a constant, NUL-terminated class name.
        let class = unsafe { objc_getClass(c"LAContext".as_ptr()) };
        if class.is_null() {
            return Err("unavailable");
        }
        // SAFETY: `+new` takes no arguments and returns a +1 object or nil.
        let new: unsafe extern "C" fn(Ref, Ref) -> Ref =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        let context = unsafe { new(class, sel_registerName(c"new".as_ptr())) };
        if context.is_null() {
            return Err("unavailable");
        }
        let context = Self(context);
        #[cfg(target_arch = "aarch64")]
        let yes: ObjCBool = true;
        #[cfg(not(target_arch = "aarch64"))]
        let yes: ObjCBool = 1;
        // SAFETY: `-setInteractionNotAllowed:` takes one Objective-C BOOL and returns void.
        let set: unsafe extern "C" fn(Ref, Ref, ObjCBool) =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        unsafe {
            set(
                context.0,
                sel_registerName(c"setInteractionNotAllowed:".as_ptr()),
                yes,
            )
        };
        Ok(context)
    }
    #[cfg(test)]
    fn interaction_not_allowed(&self) -> bool {
        interaction_not_allowed(self.0)
    }
}
/// Objective-C `BOOL` is `bool` on arm64 Darwin and `signed char` (`i8`) on x86_64 Darwin.
#[cfg(target_arch = "aarch64")]
type ObjCBool = bool;
#[cfg(not(target_arch = "aarch64"))]
type ObjCBool = i8;

#[cfg(test)]
fn interaction_not_allowed(context: Ref) -> bool {
    // SAFETY: the getter takes no arguments and returns an Objective-C BOOL.
    let get: unsafe extern "C" fn(Ref, Ref) -> ObjCBool =
        unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
    let raw = unsafe { get(context, sel_registerName(c"interactionNotAllowed".as_ptr())) };
    #[cfg(target_arch = "aarch64")]
    {
        raw
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        raw != 0
    }
}
impl Drop for NoUiContext {
    fn drop(&mut self) {
        // SAFETY: `-release` balances the +1 from `+new`.
        let release: unsafe extern "C" fn(Ref, Ref) =
            unsafe { std::mem::transmute(objc_msgSend as unsafe extern "C" fn()) };
        unsafe { release(self.0, sel_registerName(c"release".as_ptr())) };
    }
}

thread_local! {
    /// One no-UI context per thread. Each load runs on its own leased
    /// thread, so this is one context per load, never shared across threads;
    /// it is released when the thread ends.
    static CONTEXT: Result<NoUiContext, &'static str> = NoUiContext::new();
}
/// Run `f` with this thread's no-UI context, failing closed without one.
fn with_no_ui_context<T>(
    f: impl FnOnce(&NoUiContext) -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    CONTEXT.with(|context| f(context.as_ref().map_err(|reason| *reason)?))
}

fn string(value: &str) -> Result<Owned, &'static str> {
    // SAFETY: this bounded UTF-8 string is copied for the returned CFString.
    Owned::new(unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            value.as_ptr(),
            value.len() as isize,
            UTF8,
            0,
        )
    })
}
fn dictionary(entries: &[(Ref, Ref)]) -> Result<Owned, &'static str> {
    let keys: Vec<_> = entries.iter().map(|entry| entry.0).collect();
    let values: Vec<_> = entries.iter().map(|entry| entry.1).collect();
    // SAFETY: arrays remain live for this call; CF callbacks retain their values.
    Owned::new(unsafe {
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            entries.len() as isize,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        )
    })
}
#[cfg(test)]
fn array(value: Ref) -> Result<Owned, &'static str> {
    // SAFETY: callers supply a live CF object; CF callbacks retain it.
    Owned::new(unsafe {
        CFArrayCreate(
            std::ptr::null(),
            &value,
            1,
            &raw const kCFTypeArrayCallBacks,
        )
    })
}
fn is_type(value: Ref, expected: usize) -> bool {
    // SAFETY: values originate in retained CF objects or exported constants.
    !value.is_null() && unsafe { CFGetTypeID(value) == expected }
}

#[derive(Clone, Copy)]
enum Query {
    Metadata,
    /// The item's reference only, for inspecting its access list. Never
    /// asks for the payload.
    ItemRef,
    /// A payload read with authentication UI suppressed on this one query.
    SilentSecret,
    ExplicitSecret,
}
/// `context` is the no-UI `LAContext`; every kind but `ExplicitSecret`
/// carries it, and `ExplicitSecret` ignores it.
fn query_entries(
    kind: Query,
    selector: Ref,
    search_list: Option<Ref>,
    context: Ref,
) -> Vec<(Ref, Ref)> {
    // SAFETY: all constants are immutable CF values exported by Security.
    let mut entries = unsafe {
        match kind {
            Query::Metadata => vec![
                (kSecClass, kSecClassGenericPassword),
                (kSecAttrService, selector),
                (kSecMatchLimit, kSecMatchLimitAll),
                (kSecReturnAttributes, kCFBooleanTrue),
                (kSecReturnPersistentRef, kCFBooleanTrue),
                (kSecUseAuthenticationUI, kSecUseAuthenticationUIFail),
                (kSecUseAuthenticationContext, context),
            ],
            Query::ItemRef => vec![
                (kSecClass, kSecClassGenericPassword),
                (kSecValuePersistentRef, selector),
                (kSecMatchLimit, kSecMatchLimitOne),
                (kSecReturnRef, kCFBooleanTrue),
                (kSecUseAuthenticationUI, kSecUseAuthenticationUIFail),
                (kSecUseAuthenticationContext, context),
            ],
            Query::SilentSecret => vec![
                (kSecClass, kSecClassGenericPassword),
                (kSecValuePersistentRef, selector),
                (kSecMatchLimit, kSecMatchLimitOne),
                (kSecReturnData, kCFBooleanTrue),
                (kSecUseAuthenticationUI, kSecUseAuthenticationUIFail),
                (kSecUseAuthenticationContext, context),
            ],
            Query::ExplicitSecret => vec![
                (kSecClass, kSecClassGenericPassword),
                (kSecValuePersistentRef, selector),
                (kSecMatchLimit, kSecMatchLimitOne),
                (kSecReturnData, kCFBooleanTrue),
            ],
        }
    };
    if let Some(list) = search_list {
        // SAFETY: list is retained by caller for the lifetime of the query.
        entries.push((unsafe { kSecMatchSearchList }, list));
    }
    entries
}
/// Build a query. A kind that must not show UI fails closed without its
/// no-UI context, rather than running without one. The dictionary retains
/// the context, so one context serves every query of a read.
fn query(
    kind: Query,
    selector: Ref,
    search_list: Option<Ref>,
    context: Option<&NoUiContext>,
) -> Result<Owned, &'static str> {
    let context = match (kind, context) {
        (Query::ExplicitSecret, _) => std::ptr::null(),
        (_, Some(context)) => context.0,
        (_, None) => return Err("unavailable"),
    };
    dictionary(&query_entries(kind, selector, search_list, context))
}
fn execute(query: &Owned) -> Result<Option<Owned>, &'static str> {
    let mut result = std::ptr::null();
    // SAFETY: owned dictionary, initialized Copy output. Only ExplicitSecret
    // permits native UI. No global interaction setting changes.
    let status = unsafe { SecItemCopyMatching(query.0, &mut result) };
    let result = (!result.is_null()).then(|| Owned(result));
    match status {
        0 => result.map(Some).ok_or("unavailable"),
        -25300 => Ok(None),
        // errSecInteractionNotAllowed: a UI-suppressed query that would have
        // needed a dialog. The only status that justifies asking with UI.
        -25308 => Err(INTERACTION_REQUIRED),
        // User cancelled (Deny), authentication failed, no access: never
        // retried with UI, so a Deny is not followed by another dialog.
        -128 | -25293 | -25243 => Err("keychain_needs_permission"),
        _ => Err("unavailable"),
    }
}
struct Metadata {
    rows: Owned,
}
impl Metadata {
    fn row(&self) -> Ref {
        // SAFETY: metadata() validates a one-element array of dictionaries.
        unsafe { CFArrayGetValueAtIndex(self.rows.0, 0) }
    }
    fn value(&self, key: Ref) -> Ref {
        // SAFETY: retained dictionary, immutable exported key.
        unsafe { CFDictionaryGetValue(self.row(), key) }
    }
    fn persistent_ref(&self) -> Result<Ref, &'static str> {
        let value = self.value(unsafe { kSecValuePersistentRef });
        if is_type(value, unsafe { CFDataGetTypeID() }) {
            Ok(value)
        } else {
            Err("unavailable")
        }
    }
    fn revision(&self) -> Result<ItemRevision, &'static str> {
        let reference = data(self.persistent_ref()?)?;
        let mut dates = Vec::new();
        for key in unsafe { [kSecAttrCreationDate, kSecAttrModificationDate] } {
            let value = self.value(key);
            if !is_type(value, unsafe { CFDateGetTypeID() }) {
                return Err("unavailable");
            }
            // Exact f64 bits preserve subsecond changes; no timestamp rounding.
            dates.push(
                unsafe { CFDateGetAbsoluteTime(value) }
                    .to_bits()
                    .to_be_bytes(),
            );
        }
        let account = cf_string(self.value(unsafe { kSecAttrAccount }))?;
        // Neither part contains raw account names or persistent references.
        // They are equality discriminators, not security digests or IDs.
        let digest = |parts: &[&[u8]]| {
            let mut material = Vec::new();
            for part in parts {
                material.extend_from_slice(&(part.len() as u64).to_be_bytes());
                material.extend_from_slice(part);
            }
            uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, &material).to_string()
        };
        Ok(ItemRevision {
            item: digest(&[&reference, &dates[0], account.as_bytes()]),
            content: digest(&[&reference, &dates[0], &dates[1], account.as_bytes()]),
        })
    }
}
/// A CFString's UTF-8 contents, bounded.
fn cf_string(value: Ref) -> Result<String, &'static str> {
    if !is_type(value, unsafe { CFStringGetTypeID() }) {
        return Err("unavailable");
    }
    // SAFETY: a validated CFString the caller keeps alive through the copy.
    let capacity = unsafe { CFStringGetMaximumSizeForEncoding(CFStringGetLength(value), UTF8) };
    if !(0..=32768).contains(&capacity) {
        return Err("unavailable");
    }
    let mut bytes = vec![0u8; capacity as usize + 1];
    if unsafe { CFStringGetCString(value, bytes.as_mut_ptr().cast(), bytes.len() as isize, UTF8) }
        == 0
    {
        return Err("unavailable");
    }
    let end = bytes.iter().position(|b| *b == 0).ok_or("unavailable")?;
    bytes.truncate(end);
    String::from_utf8(bytes).map_err(|_| "unavailable")
}
fn metadata(
    service: &str,
    search_list: Option<Ref>,
    context: &NoUiContext,
) -> Result<Option<Metadata>, &'static str> {
    metadata_for(service, None, search_list, context)
}
/// Narrow a query to one account. The caller keeps `account` alive for as
/// long as the query.
fn with_account(mut entries: Vec<(Ref, Ref)>, account: Option<&Owned>) -> Vec<(Ref, Ref)> {
    if let Some(account) = account {
        // SAFETY: an immutable key exported by Security.
        entries.push((unsafe { kSecAttrAccount }, account.0));
    }
    entries
}
/// The metadata query for a service, narrowed to one account when given:
/// the Antigravity item shares its service name, "gemini", with any other
/// tool's, so only the exact account is ever matched.
fn metadata_for(
    service: &str,
    account: Option<&str>,
    search_list: Option<Ref>,
    context: &NoUiContext,
) -> Result<Option<Metadata>, &'static str> {
    let service = string(service)?;
    let account = account.map(string).transpose()?;
    let entries = with_account(
        query_entries(Query::Metadata, service.0, search_list, context.0),
        account.as_ref(),
    );
    let query = dictionary(&entries)?;
    let Some(rows) = execute(&query)? else {
        return Ok(None);
    };
    if !is_type(rows.0, unsafe { CFArrayGetTypeID() }) {
        return Err("unavailable");
    }
    // Never guess among duplicate service accounts or silently cross profiles.
    if unsafe { CFArrayGetCount(rows.0) } != 1 {
        return Err("unavailable");
    }
    let row = unsafe { CFArrayGetValueAtIndex(rows.0, 0) };
    if !is_type(row, unsafe { CFDictionaryGetTypeID() }) {
        return Err("unavailable");
    }
    Ok(Some(Metadata { rows }))
}
fn data(value: Ref) -> Result<Vec<u8>, &'static str> {
    if !is_type(value, unsafe { CFDataGetTypeID() }) {
        return Err("unavailable");
    }
    // SAFETY: validated CFData retained by the caller through the copy.
    let length = unsafe { CFDataGetLength(value) };
    if !(0..=MAX_BYTES).contains(&length) {
        return Err("unavailable");
    }
    if length == 0 {
        return Ok(Vec::new());
    }
    let bytes = unsafe { CFDataGetBytePtr(value) };
    if bytes.is_null() {
        return Err("unavailable");
    }
    Ok(unsafe { std::slice::from_raw_parts(bytes, length as usize) }.to_vec())
}

/// What an item's decrypt access list says about this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    /// Some entry admits this process without a prompt.
    Allowed,
    /// Every entry was inspected and none admits it.
    Rejected,
    /// The list could not be fully inspected.
    Indeterminate,
}

/// One decrypt entry. `applications` is `None` when the entry names no
/// applications (any caller), otherwise each trusted application's check of
/// this process: `Some(0)` satisfied, `Some(REQUIREMENT_FAILED)` checked and
/// not satisfied, anything else unknown.
fn entry_access(prompt_selector: u16, applications: Option<&[Option<i32>]>) -> Access {
    // Any prompt condition may apply to this process; a background read
    // cannot prove it does not.
    if prompt_selector != 0 {
        return Access::Rejected;
    }
    let Some(applications) = applications else {
        return Access::Allowed;
    };
    if applications.contains(&Some(0)) {
        Access::Allowed
    } else if applications
        .iter()
        .all(|status| *status == Some(REQUIREMENT_FAILED))
    {
        Access::Rejected
    } else {
        Access::Indeterminate
    }
}

/// The whole list: allowed if any entry allows, rejected only if every entry
/// was inspected and rejects. An empty list proves nothing.
fn list_access(entries: impl IntoIterator<Item = Access>) -> Access {
    let mut seen = false;
    let mut incomplete = false;
    for entry in entries {
        seen = true;
        match entry {
            Access::Allowed => return Access::Allowed,
            Access::Indeterminate => incomplete = true,
            Access::Rejected => {}
        }
    }
    if !seen || incomplete {
        Access::Indeterminate
    } else {
        Access::Rejected
    }
}

/// `SecTrustedApplicationCopyRequirement`, which Security exports without a
/// public header. Resolved at run time so its absence means "cannot tell".
type CopyRequirement = unsafe extern "C" fn(Ref, *mut Ref) -> i32;
fn copy_requirement() -> Option<CopyRequirement> {
    static SYMBOL: std::sync::OnceLock<Option<CopyRequirement>> = std::sync::OnceLock::new();
    *SYMBOL.get_or_init(|| {
        // SAFETY: a constant system framework path and symbol name. The
        // handle is never closed, so the function pointer stays valid.
        let symbol = unsafe {
            let handle = dlopen(
                c"/System/Library/Frameworks/Security.framework/Security".as_ptr(),
                RTLD_NOW,
            );
            if handle.is_null() {
                return None;
            }
            dlsym(handle, c"SecTrustedApplicationCopyRequirement".as_ptr())
        };
        // SAFETY: the symbol has this signature in every macOS that exports it.
        (!symbol.is_null())
            .then(|| unsafe { std::mem::transmute::<*mut c_void, CopyRequirement>(symbol) })
    })
}

/// A requirement's check of this process, remembered per requirement. Only
/// a finished answer (satisfied or `REQUIREMENT_FAILED`) is kept: the running
/// image does not change, so neither does that answer, including after the
/// app is updated on disk underneath it. Anything else is asked again.
fn remembered_check(
    memo: &std::sync::Mutex<std::collections::HashMap<Vec<u8>, i32>>,
    requirement: Vec<u8>,
    check: impl FnOnce() -> i32,
) -> i32 {
    if let Some(status) = memo.lock().ok().and_then(|m| m.get(&requirement).copied()) {
        return status;
    }
    let status = check();
    if status == 0 || status == REQUIREMENT_FAILED {
        if let Ok(mut memo) = memo.lock() {
            memo.insert(requirement, status);
        }
    }
    status
}
fn requirement_checks() -> &'static std::sync::Mutex<std::collections::HashMap<Vec<u8>, i32>> {
    static MEMO: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<Vec<u8>, i32>>> =
        std::sync::OnceLock::new();
    MEMO.get_or_init(Default::default)
}

/// This process's own partition IDs: its signing team (`teamid:`), and its
/// code-directory hash (`cdhash:`), which securityd uses for an ad-hoc or
/// unsigned build and adds to an item's list on "Always Allow".
struct OwnCode {
    team: Option<String>,
    cdhash: Option<String>,
}
fn own_code() -> &'static OwnCode {
    static OWN: std::sync::OnceLock<OwnCode> = std::sync::OnceLock::new();
    OWN.get_or_init(|| {
        let unknown = || OwnCode {
            team: None,
            cdhash: None,
        };
        let mut code = std::ptr::null();
        // SAFETY: default flags; the copy is released by Owned.
        if unsafe { SecCodeCopySelf(0, &mut code) } != 0 {
            return unknown();
        }
        let Ok(code) = Owned::new(code) else {
            return unknown();
        };
        let mut information = std::ptr::null();
        // SAFETY: a live code object; the copy is released by Owned.
        if unsafe { SecCodeCopySigningInformation(code.0, SIGNING_INFORMATION, &mut information) }
            != 0
        {
            return unknown();
        }
        let Ok(information) = Owned::new(information) else {
            return unknown();
        };
        if !is_type(information.0, unsafe { CFDictionaryGetTypeID() }) {
            return unknown();
        }
        let team = unsafe { CFDictionaryGetValue(information.0, kSecCodeInfoTeamIdentifier) };
        let unique = unsafe { CFDictionaryGetValue(information.0, kSecCodeInfoUnique) };
        OwnCode {
            team: cf_string(team).ok().filter(|team| !team.is_empty()),
            cdhash: data(unique)
                .ok()
                .filter(|hash| !hash.is_empty())
                .map(|hash| hash.iter().map(|b| format!("{b:02x}")).collect()),
        }
    })
}

/// The partition IDs in a `partition_id` access-list entry's description:
/// a hex-encoded XML property list whose `Partitions` key holds strings.
fn partitions(description: &str) -> Option<Vec<String>> {
    if !description.len().is_multiple_of(2) || description.len() > 65_536 {
        return None;
    }
    let bytes = (0..description.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(description.get(i..i + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    // SAFETY: a bounded local buffer copied into a new CFData.
    let data =
        Owned::new(unsafe { CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize) })
            .ok()?;
    let list = Owned::new(unsafe {
        CFPropertyListCreateWithData(
            std::ptr::null(),
            data.0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    })
    .ok()?;
    if !is_type(list.0, unsafe { CFDictionaryGetTypeID() }) {
        return None;
    }
    let key = string("Partitions").ok()?;
    let array = unsafe { CFDictionaryGetValue(list.0, key.0) };
    if !is_type(array, unsafe { CFArrayGetTypeID() }) {
        return None;
    }
    (0..unsafe { CFArrayGetCount(array) })
        .map(|i| cf_string(unsafe { CFArrayGetValueAtIndex(array, i) }).ok())
        .collect()
}

/// One `partition_id` entry. `None` partitions: the description could not be
/// read. A process outside the listed partitions is asked for the keychain
/// password even when the access list trusts it, so only this build's own
/// partition admits it: `teamid:` for a signed build, or `cdhash:` for the
/// exact code an "Always Allow" was given to. Hashes compare without case.
fn partition_access(
    partitions: Option<&[String]>,
    team: Option<&str>,
    cdhash: Option<&str>,
) -> Access {
    let Some(partitions) = partitions else {
        return Access::Indeterminate;
    };
    if team.is_none() && cdhash.is_none() {
        return Access::Indeterminate;
    }
    let admitted = partitions.iter().any(|partition| {
        team.is_some_and(|team| partition.strip_prefix("teamid:") == Some(team))
            || cdhash.is_some_and(|hash| {
                partition
                    .strip_prefix("cdhash:")
                    .is_some_and(|listed| listed.eq_ignore_ascii_case(hash))
            })
    });
    if admitted {
        Access::Allowed
    } else {
        Access::Rejected
    }
}

/// The one partition that admits `/usr/bin/security`: Apple's command-line
/// tools are `apple-tool:`. Claude Code writes its item through that tool,
/// so this stays on the item's list across every token renewal.
fn tool_partition_access(partitions: Option<&[String]>) -> Access {
    match partitions {
        None => Access::Indeterminate,
        Some(listed) if listed.iter().any(|p| p == "apple-tool:") => Access::Allowed,
        Some(_) => Access::Rejected,
    }
}

/// Apple's keychain tool, run by absolute path only.
const SECURITY_TOOL: &str = "/usr/bin/security";

/// Whose access a silent read is checked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Subject {
    /// This running process, by its own code signature and partition.
    ThisProcess,
    /// `/usr/bin/security`, by its on-disk signature and `apple-tool:`.
    SecurityTool,
}

/// `/usr/bin/security`'s static code, or `None` when it cannot be opened.
fn security_tool_code() -> Option<Owned> {
    let url = Owned::new(unsafe {
        CFURLCreateFromFileSystemRepresentation(
            std::ptr::null(),
            SECURITY_TOOL.as_ptr(),
            SECURITY_TOOL.len() as isize,
            0,
        )
    })
    .ok()?;
    let mut code = std::ptr::null();
    // SAFETY: a live file URL; the copy is released by Owned.
    if unsafe { SecStaticCodeCreateWithPath(url.0, 0, &mut code) } != 0 {
        return None;
    }
    Owned::new(code).ok()
}
/// An item's access object and its decrypt access list, read with UI
/// suppressed. Never the payload.
fn access_lists(
    persistent_ref: Ref,
    search_list: Option<Ref>,
    context: &NoUiContext,
) -> Option<(Owned, Owned)> {
    let Ok(query) = query(Query::ItemRef, persistent_ref, search_list, Some(context)) else {
        return None;
    };
    let Ok(Some(item)) = execute(&query) else {
        return None;
    };
    if !is_type(item.0, unsafe { SecKeychainItemGetTypeID() }) {
        return None;
    }
    let mut access = std::ptr::null();
    // SAFETY: a validated keychain item; the copy is released by Owned.
    if unsafe { SecKeychainItemCopyAccess(item.0, &mut access) } != 0 {
        return None;
    }
    let Ok(access) = Owned::new(access) else {
        return None;
    };
    // SAFETY: a live SecAccess and an exported authorization constant.
    let acls =
        Owned::new(unsafe { SecAccessCopyMatchingACLList(access.0, kSecACLAuthorizationDecrypt) })
            .ok()?;
    if !is_type(acls.0, unsafe { CFArrayGetTypeID() }) {
        return None;
    }
    Some((access, acls))
}

/// Whether the item admits `subject` without a prompt: its
/// decrypt access list trusts that code, and its partition list holds that
/// code's partition. Reads the item reference and its access list only,
/// never the payload, with UI suppressed.
fn silent_access(
    persistent_ref: Ref,
    search_list: Option<Ref>,
    context: &NoUiContext,
    subject: Subject,
) -> Access {
    let Some(copy_requirement) = copy_requirement() else {
        return Access::Indeterminate;
    };
    let Some((access, acls)) = access_lists(persistent_ref, search_list, context) else {
        return Access::Indeterminate;
    };
    // SAFETY: a live SecAccess and an exported authorization constant.
    let partition = match Owned::new(unsafe {
        SecAccessCopyMatchingACLList(access.0, kSecACLAuthorizationPartitionID)
    }) {
        // An item with no partition entry predates partition lists, and
        // securityd does not ask for it; the access list alone decides.
        Ok(entries)
            if is_type(entries.0, unsafe { CFArrayGetTypeID() })
                && unsafe { CFArrayGetCount(entries.0) } == 0 =>
        {
            Access::Allowed
        }
        Ok(entries) if is_type(entries.0, unsafe { CFArrayGetTypeID() }) => {
            list_access((0..unsafe { CFArrayGetCount(entries.0) }).map(|index| {
                let entry = unsafe { CFArrayGetValueAtIndex(entries.0, index) };
                let mut applications = std::ptr::null();
                let mut description = std::ptr::null();
                let mut selector = 0u16;
                if unsafe {
                    SecACLCopyContents(entry, &mut applications, &mut description, &mut selector)
                } != 0
                {
                    return Access::Indeterminate;
                }
                let _applications = Owned::new(applications).ok();
                let listed = Owned::new(description)
                    .ok()
                    .and_then(|description| cf_string(description.0).ok())
                    .and_then(|description| partitions(&description));
                match subject {
                    Subject::ThisProcess => {
                        let own = own_code();
                        partition_access(
                            listed.as_deref(),
                            own.team.as_deref(),
                            own.cdhash.as_deref(),
                        )
                    }
                    Subject::SecurityTool => tool_partition_access(listed.as_deref()),
                }
            }))
        }
        // NULL is an error, not an empty list: fail closed.
        _ => Access::Indeterminate,
    };
    if partition != Access::Allowed {
        return partition;
    }
    decrypt_access(&acls, subject, copy_requirement)
}

/// The decrypt access list's answer for `subject`, partitions aside.
fn decrypt_access(acls: &Owned, subject: Subject, copy_requirement: CopyRequirement) -> Access {
    let code = match subject {
        Subject::ThisProcess => {
            let mut code = std::ptr::null();
            // SAFETY: default flags; the copy is released by Owned.
            if unsafe { SecCodeCopySelf(0, &mut code) } != 0 {
                return Access::Indeterminate;
            }
            match Owned::new(code) {
                Ok(code) => code,
                Err(_) => return Access::Indeterminate,
            }
        }
        Subject::SecurityTool => match security_tool_code() {
            Some(code) => code,
            None => return Access::Indeterminate,
        },
    };
    let count = unsafe { CFArrayGetCount(acls.0) };
    list_access((0..count).map(|index| {
        // SAFETY: index is within the array's count; acls outlives the call.
        let acl = unsafe { CFArrayGetValueAtIndex(acls.0, index) };
        let mut applications = std::ptr::null();
        let mut description = std::ptr::null();
        let mut selector = 0u16;
        if unsafe { SecACLCopyContents(acl, &mut applications, &mut description, &mut selector) }
            != 0
        {
            return Access::Indeterminate;
        }
        let _description = Owned::new(description).ok();
        let Ok(applications) = Owned::new(applications) else {
            return entry_access(selector, None);
        };
        if !is_type(applications.0, unsafe { CFArrayGetTypeID() }) {
            return Access::Indeterminate;
        }
        let statuses: Vec<Option<i32>> = (0..unsafe { CFArrayGetCount(applications.0) })
            .map(|index| {
                let application = unsafe { CFArrayGetValueAtIndex(applications.0, index) };
                let mut requirement = std::ptr::null();
                // SAFETY: a trusted-application element of a live array.
                if unsafe { copy_requirement(application, &mut requirement) } != 0 {
                    return None;
                }
                let requirement = Owned::new(requirement).ok()?;
                let mut bytes = std::ptr::null();
                // SAFETY: a live requirement; the copy is released by Owned.
                if unsafe { SecRequirementCopyData(requirement.0, 0, &mut bytes) } != 0 {
                    return None;
                }
                let bytes = data(Owned::new(bytes).ok()?.0).ok()?;
                // SAFETY: this process's code and a live requirement. Basic
                // validation matches the signing identity securityd checks,
                // without rehashing the bundle on every call.
                Some(match subject {
                    Subject::ThisProcess => {
                        remembered_check(requirement_checks(), bytes, || unsafe {
                            SecCodeCheckValidity(code.0, BASIC_VALIDATE_ONLY, requirement.0)
                        })
                    }
                    // The tool on disk can change under a running process
                    // (an OS update), so its answer is not remembered.
                    Subject::SecurityTool => unsafe {
                        SecStaticCodeCheckValidity(code.0, BASIC_VALIDATE_ONLY, requirement.0)
                    },
                })
            })
            .collect();
        entry_access(selector, Some(&statuses))
    }))
}

// errSecInteractionNotAllowed. Callers above this module see it only from a
// silent read; everywhere else it is a permission need.
use super::INTERACTION_REQUIRED;

use super::ItemRevision;

#[cfg(not(test))]
pub(super) fn version(service: &str) -> Result<Option<ItemRevision>, &'static str> {
    with_no_ui_context(|context| {
        metadata(service, None, context)
            .map_err(permission_label)?
            .map(|m| m.revision())
            .transpose()
    })
}
#[cfg(not(test))]
pub(super) fn read(service: &str, allow_ui: bool) -> Result<Option<Vec<u8>>, &'static str> {
    read_in(service, None, allow_ui)
}

/// How long the tool may take. It runs only after the access list shows it
/// is admitted without a prompt; a run that still hangs is killed, which
/// also dismisses any dialog it might have raised.
const TOOL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The payload `security find-generic-password -w` printed: the bytes as
/// they are when every byte is printable, otherwise lowercase hex, either
/// way followed by exactly one newline. Lowercase hex of even length is
/// therefore decoded; a printable payload that happens to look like that
/// decodes to bytes its caller's parser rejects, never to a guess that
/// parses. Anything without the one trailing newline is refused.
fn decode_security_output(mut printed: Vec<u8>) -> Option<Vec<u8>> {
    let decoded = (|| {
        let body = printed.strip_suffix(b"\n")?;
        if body.ends_with(b"\n") {
            return None;
        }
        let hex = !body.is_empty()
            && body.len().is_multiple_of(2)
            && body
                .iter()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b));
        if !hex {
            return Some(body.to_vec());
        }
        let nibble = |b: u8| {
            if b.is_ascii_digit() {
                b - b'0'
            } else {
                b - b'a' + 10
            }
        };
        Some(
            (0..body.len())
                .step_by(2)
                .map(|i| (nibble(body[i]) << 4) | nibble(body[i + 1]))
                .collect(),
        )
    })();
    super::wipe(&mut printed);
    decoded
}

/// Read one item's payload through `/usr/bin/security`, by absolute path,
/// with an empty environment and no stdin. The payload arrives on a pipe,
/// never in an argument; stderr, which can name the item, is discarded.
/// `keychain` names the one keychain to search (tests only); without it
/// the tool searches the user's default list, as the native query does.
/// Any failure is `INTERACTION_REQUIRED`, which leaves the item to a
/// user-pressed Refresh.
fn security_tool_read(
    service: &str,
    account: Option<&str>,
    keychain: Option<&std::path::Path>,
) -> Result<Vec<u8>, &'static str> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut command = Command::new(SECURITY_TOOL);
    command
        .env_clear()
        .arg("find-generic-password")
        .args(["-s", service]);
    if let Some(account) = account {
        command.args(["-a", account]);
    }
    command.arg("-w");
    if let Some(keychain) = keychain {
        command.arg(keychain);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| INTERACTION_REQUIRED)?;
    let mut stdout = child.stdout.take().ok_or(INTERACTION_REQUIRED)?;
    // Hex doubles the payload; one more byte for the newline, one to see
    // an oversized answer.
    let limit = 2 * MAX_BYTES as u64 + 2;
    let reader = std::thread::spawn(move || {
        let mut printed = Vec::new();
        let read = (&mut stdout).take(limit).read_to_end(&mut printed);
        (read, printed)
    });
    let deadline = std::time::Instant::now() + TOOL_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let (read, mut printed) = reader.join().map_err(|_| INTERACTION_REQUIRED)?;
    if !status.is_some_and(|status| status.success())
        || read.is_err()
        || printed.len() as u64 >= limit
    {
        super::wipe(&mut printed);
        return Err(INTERACTION_REQUIRED);
    }
    decode_security_output(printed).ok_or(INTERACTION_REQUIRED)
}
/// The one item of an exact service and account, with the same silent-first
/// rules as `read`.
#[cfg(not(test))]
pub(super) fn read_account(
    service: &str,
    account: &str,
    allow_ui: bool,
) -> Result<Option<Vec<u8>>, &'static str> {
    with_no_ui_context(|context| {
        read_with_account(service, Some(account), None, None, allow_ui, context)
    })
}
fn permission_label(reason: &'static str) -> &'static str {
    if reason == INTERACTION_REQUIRED {
        "keychain_needs_permission"
    } else {
        reason
    }
}
fn read_in(
    service: &str,
    search_list: Option<Ref>,
    allow_ui: bool,
) -> Result<Option<Vec<u8>>, &'static str> {
    // This thread's no-UI context serves every query of this read.
    with_no_ui_context(|context| read_with(service, search_list, allow_ui, context))
}
fn read_with(
    service: &str,
    search_list: Option<Ref>,
    allow_ui: bool,
    context: &NoUiContext,
) -> Result<Option<Vec<u8>>, &'static str> {
    read_with_account(service, None, search_list, None, allow_ui, context)
}
/// `tool_keychain` is the path of the one keychain in `search_list`, for the
/// tool; a search list without it never runs the tool, which would search
/// the user's own list instead.
fn read_with_account(
    service: &str,
    account: Option<&str>,
    search_list: Option<Ref>,
    tool_keychain: Option<&std::path::Path>,
    allow_ui: bool,
    context: &NoUiContext,
) -> Result<Option<Vec<u8>>, &'static str> {
    // A locked keychain can refuse even the attribute query. On a silent
    // read that is an interaction need; with UI allowed it is final.
    let item = metadata_for(service, account, search_list, context).map_err(|reason| {
        if allow_ui {
            permission_label(reason)
        } else {
            reason
        }
    })?;
    let Some(item) = item else {
        return Ok(None);
    };
    let before = item.revision()?;
    // Without UI, read the payload only when the access list already admits
    // this process, or else admits `/usr/bin/security`, which then reads
    // it. Anything else is left to a user-pressed Refresh.
    let reference = item.persistent_ref()?;
    if !allow_ui
        && silent_access(reference, search_list, context, Subject::ThisProcess) != Access::Allowed
    {
        let tool_can_search = search_list.is_none() || tool_keychain.is_some();
        if !tool_can_search
            || silent_access(reference, search_list, context, Subject::SecurityTool)
                != Access::Allowed
        {
            return Err(INTERACTION_REQUIRED);
        }
        let mut bytes = security_tool_read(service, account, tool_keychain)?;
        let after = metadata_for(service, account, search_list, context)
            .map_err(permission_label)?
            .map(|m| m.revision())
            .transpose()?;
        if after.as_ref() != Some(&before) {
            super::wipe(&mut bytes);
            return Err("credential_changed");
        }
        return Ok(Some(bytes));
    }
    let query = query(
        if allow_ui {
            Query::ExplicitSecret
        } else {
            Query::SilentSecret
        },
        item.persistent_ref()?,
        search_list,
        Some(context),
    )?;
    let Some(result) = execute(&query)? else {
        return Ok(None);
    };
    let after = metadata_for(service, account, search_list, context)
        .map_err(permission_label)?
        .map(|m| m.revision())
        .transpose()?;
    if after.as_ref() != Some(&before) {
        return Err("credential_changed");
    }
    data(result.0).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_query_cannot_request_payload_or_interactive_authentication() {
        let service = string("Claude Code-credentials-fixture").unwrap();
        let context = NoUiContext::new().unwrap();
        let entries = query_entries(Query::Metadata, service.0, None, context.0);
        unsafe {
            assert!(!entries.iter().any(|(key, _)| *key == kSecReturnData));
            assert!(entries.contains(&(kSecUseAuthenticationUI, kSecUseAuthenticationUIFail)));
            assert!(entries.contains(&(kSecAttrService, service.0)));
            assert!(entries.contains(&(kSecUseAuthenticationContext, context.0)));
            let secret = query_entries(Query::ExplicitSecret, service.0, None, context.0);
            assert!(secret.contains(&(kSecReturnData, kCFBooleanTrue)));
            assert!(!secret.iter().any(|(key, _)| *key == kSecAttrService));
            assert!(
                !secret
                    .iter()
                    .any(|(key, _)| *key == kSecUseAuthenticationUI)
            );
            assert!(
                !secret
                    .iter()
                    .any(|(key, _)| *key == kSecUseAuthenticationContext)
            );
        }
    }

    /// Antigravity's item shares the service name "gemini": its metadata
    /// query must also name the account, or another tool's item could match.
    #[test]
    fn an_account_scoped_metadata_query_names_service_and_account() {
        let service = string(super::super::ANTIGRAVITY_SERVICE).unwrap();
        let account = string(super::super::ANTIGRAVITY_ACCOUNT).unwrap();
        let context = NoUiContext::new().unwrap();
        let scoped = with_account(
            query_entries(Query::Metadata, service.0, None, context.0),
            Some(&account),
        );
        let unscoped = with_account(
            query_entries(Query::Metadata, service.0, None, context.0),
            None,
        );
        unsafe {
            assert!(scoped.contains(&(kSecAttrService, service.0)));
            assert!(scoped.contains(&(kSecAttrAccount, account.0)));
            assert!(!scoped.iter().any(|(key, _)| *key == kSecReturnData));
            assert!(scoped.contains(&(kSecUseAuthenticationUI, kSecUseAuthenticationUIFail)));
            assert!(!unscoped.iter().any(|(key, _)| *key == kSecAttrAccount));
        }
    }

    #[test]
    fn silent_secret_query_suppresses_authentication_ui() {
        let service = string("Claude Code-credentials-fixture").unwrap();
        let context = NoUiContext::new().unwrap();
        let entries = query_entries(Query::SilentSecret, service.0, None, context.0);
        unsafe {
            assert!(entries.contains(&(kSecReturnData, kCFBooleanTrue)));
            assert!(entries.contains(&(kSecUseAuthenticationUI, kSecUseAuthenticationUIFail)));
            assert!(entries.contains(&(kSecUseAuthenticationContext, context.0)));
            assert!(entries.contains(&(kSecValuePersistentRef, service.0)));
        }
    }

    #[test]
    fn a_no_ui_query_without_its_context_is_refused() {
        let service = string("Claude Code-credentials-fixture").unwrap();
        for kind in [Query::Metadata, Query::ItemRef, Query::SilentSecret] {
            assert!(query(kind, service.0, None, None).is_err());
        }
        assert!(query(Query::ExplicitSecret, service.0, None, None).is_ok());
    }

    /// The live Claude Code item's `partition_id` description, recorded
    /// 2026-11-01 from its access list (attributes only).
    const LIVE_PARTITIONS: &str = "3c3f786d6c2076657273696f6e3d22312e302220656e636f64696e673d225554462d38223f3e0a3c21444f435459504520706c697374205055424c494320222d2f2f4170706c652f2f44544420504c49535420312e302f2f454e222022687474703a2f2f7777772e6170706c652e636f6d2f445444732f50726f70657274794c6973742d312e302e647464223e0a3c706c6973742076657273696f6e3d22312e30223e0a3c646963743e0a093c6b65793e506172746974696f6e733c2f6b65793e0a093c61727261793e0a09093c737472696e673e6170706c652d746f6f6c3a3c2f737472696e673e0a09093c737472696e673e7465616d69643a4b5853574a4e375759383c2f737472696e673e0a093c2f61727261793e0a3c2f646963743e0a3c2f706c6973743e0a";

    #[test]
    fn the_partition_list_is_read_from_its_description() {
        assert_eq!(
            partitions(LIVE_PARTITIONS).unwrap(),
            ["apple-tool:", "teamid:KXSWJN7WY8"]
        );
        assert!(partitions("zz").is_none());
        assert!(partitions("abc").is_none());
        assert!(partitions("3c3f").is_none());
    }

    #[test]
    fn only_this_builds_own_partition_admits_a_silent_read() {
        let listed = partitions(LIVE_PARTITIONS).unwrap();
        let team = Some("KXSWJN7WY8");
        assert_eq!(partition_access(Some(&listed), team, None), Access::Allowed);
        // Trusted by the access list is not enough: another team is outside
        // the partition list.
        assert_eq!(
            partition_access(Some(&listed), Some("OTHERTEAM1"), None),
            Access::Rejected
        );
        // An ad-hoc build is known by its code-directory hash, which an
        // "Always Allow" adds to the list.
        let hash = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            partition_access(Some(&listed), None, Some(hash)),
            Access::Rejected
        );
        let mut allowed = listed.clone();
        allowed.push(format!("cdhash:{}", hash.to_ascii_uppercase()));
        assert_eq!(
            partition_access(Some(&allowed), None, Some(hash)),
            Access::Allowed
        );
        // A process with neither cannot be matched.
        assert_eq!(
            partition_access(Some(&listed), None, None),
            Access::Indeterminate
        );
        // `apple-tool:` names Apple's tools, never this app.
        assert_eq!(
            partition_access(Some(&["apple-tool:".to_string()]), team, Some(hash)),
            Access::Rejected
        );
        // A team ID only matches whole.
        assert_eq!(
            partition_access(Some(&["teamid:KXSWJN7WY8X".to_string()]), team, None),
            Access::Rejected
        );
        assert_eq!(partition_access(None, team, None), Access::Indeterminate);
    }

    /// Claude Code writes its item with `/usr/bin/security`, so the item's
    /// partition list is `apple-tool:`, and an "Always Allow" given to this
    /// app is dropped from it at Claude Code's next token renewal. The tool
    /// itself stays admitted, so it is the one subject read through then.
    #[test]
    fn the_security_tool_is_admitted_by_the_apple_tool_partition_only() {
        let listed = partitions(LIVE_PARTITIONS).unwrap();
        assert_eq!(tool_partition_access(Some(&listed)), Access::Allowed);
        assert_eq!(
            tool_partition_access(Some(&["apple-tool:".to_string()])),
            Access::Allowed
        );
        for other in ["apple:", "teamid:KXSWJN7WY8", "apple-tool:x", "apple-tool"] {
            assert_eq!(
                tool_partition_access(Some(&[other.to_string()])),
                Access::Rejected,
                "{other}"
            );
        }
        assert_eq!(tool_partition_access(Some(&[])), Access::Rejected);
        assert_eq!(tool_partition_access(None), Access::Indeterminate);
    }

    /// `security find-generic-password -w` prints a payload of printable
    /// bytes as it is and any other payload as lowercase hex, either way
    /// followed by one newline. Anything else is refused, never guessed at.
    #[test]
    fn security_tool_output_is_decoded_exactly() {
        let cases: &[(&[u8], Option<&[u8]>)] = &[
            (b"{\"a\":1}\n", Some(b"{\"a\":1}")),
            (b"\n", Some(b"")),
            // A tab, newline or high byte makes the tool print hex.
            (b"610962\n", Some(b"a\tb")),
            (b"00ff0a41\n", Some(&[0x00, 0xff, 0x0a, 0x41])),
            // Not the tool's hex form: kept as printed.
            (b"ABCD\n", Some(b"ABCD")),
            (b"abc\n", Some(b"abc")),
            (b"{\"a\":1}", None),
            (b"{\"a\":1}\n\n", None),
            (b"", None),
        ];
        for (printed, expected) in cases {
            assert_eq!(
                decode_security_output(printed.to_vec()).as_deref(),
                *expected,
                "{:?}",
                String::from_utf8_lossy(printed)
            );
        }
    }

    #[test]
    fn each_thread_reuses_one_no_ui_context() {
        let first = with_no_ui_context(|context| Ok(context.0 as usize)).unwrap();
        let again = with_no_ui_context(|context| Ok(context.0 as usize)).unwrap();
        assert_eq!(first, again);
        assert!(with_no_ui_context(|context| Ok(context.interaction_not_allowed())).unwrap());
        let other =
            std::thread::spawn(|| with_no_ui_context(|context| Ok(context.0 as usize)).unwrap())
                .join()
                .unwrap();
        assert_ne!(first, other);
    }

    #[test]
    fn a_finished_requirement_check_is_remembered_and_nothing_else_is() {
        let memo = std::sync::Mutex::new(std::collections::HashMap::new());
        let counter = std::cell::Cell::new(0);
        let calls = &counter;
        let check = |status| {
            move || {
                calls.set(calls.get() + 1);
                status
            }
        };
        assert_eq!(remembered_check(&memo, b"req-a".to_vec(), check(0)), 0);
        assert_eq!(remembered_check(&memo, b"req-a".to_vec(), check(-1)), 0);
        assert_eq!(calls.get(), 1);
        assert_eq!(
            remembered_check(&memo, b"req-b".to_vec(), check(REQUIREMENT_FAILED)),
            REQUIREMENT_FAILED
        );
        assert_eq!(
            remembered_check(&memo, b"req-b".to_vec(), check(0)),
            REQUIREMENT_FAILED
        );
        assert_eq!(calls.get(), 2);
        // An error (for example the code changed on disk) is asked again.
        assert_eq!(
            remembered_check(&memo, b"req-c".to_vec(), check(-67068)),
            -67068
        );
        assert_eq!(remembered_check(&memo, b"req-c".to_vec(), check(0)), 0);
        assert_eq!(calls.get(), 4);
    }

    #[test]
    fn the_symbol_lookup_is_made_once() {
        let first = copy_requirement().map(|f| f as usize);
        assert_eq!(copy_requirement().map(|f| f as usize), first);
    }

    #[test]
    fn the_no_ui_context_forbids_interaction() {
        let context = NoUiContext::new().unwrap();
        assert!(context.interaction_not_allowed());
    }

    /// The built query keeps its own reference to the context after ours is
    /// released, and an explicit read has none. Builds dictionaries only;
    /// never runs a query.
    #[test]
    fn built_no_ui_queries_retain_their_context() {
        let service = string("Claude Code-credentials-fixture").unwrap();
        for kind in [Query::Metadata, Query::ItemRef, Query::SilentSecret] {
            let built = {
                let context = NoUiContext::new().unwrap();
                query(kind, service.0, None, Some(&context)).unwrap()
            };
            let context = unsafe { CFDictionaryGetValue(built.0, kSecUseAuthenticationContext) };
            assert!(!context.is_null());
            assert!(interaction_not_allowed(context));
        }
        let context = NoUiContext::new().unwrap();
        let built = query(Query::ExplicitSecret, service.0, None, Some(&context)).unwrap();
        assert!(unsafe { CFDictionaryGetValue(built.0, kSecUseAuthenticationContext) }.is_null());
    }

    #[test]
    fn the_access_list_query_asks_for_the_item_reference_never_the_payload() {
        let service = string("Claude Code-credentials-fixture").unwrap();
        let context = NoUiContext::new().unwrap();
        let entries = query_entries(Query::ItemRef, service.0, None, context.0);
        unsafe {
            assert!(entries.contains(&(kSecReturnRef, kCFBooleanTrue)));
            assert!(!entries.iter().any(|(key, _)| *key == kSecReturnData));
            assert!(entries.contains(&(kSecUseAuthenticationUI, kSecUseAuthenticationUIFail)));
            assert!(entries.contains(&(kSecUseAuthenticationContext, context.0)));
            assert!(entries.contains(&(kSecValuePersistentRef, service.0)));
        }
    }

    /// Fails if a macOS release stops exporting the symbol, which would turn
    /// every background read into a skipped one.
    #[test]
    fn the_requirement_copy_symbol_resolves() {
        assert!(copy_requirement().is_some());
    }

    #[test]
    fn only_an_entry_that_admits_this_process_without_a_prompt_allows_a_silent_read() {
        // An entry naming no applications admits any caller, unless it
        // carries a prompt condition.
        assert_eq!(entry_access(0, None), Access::Allowed);
        assert_eq!(entry_access(0x0010, None), Access::Rejected);
        // One satisfied requirement is enough.
        assert_eq!(
            entry_access(0, Some(&[Some(REQUIREMENT_FAILED), Some(0)])),
            Access::Allowed
        );
        assert_eq!(entry_access(0x0001, Some(&[Some(0)])), Access::Rejected);
        // Every requirement checked and failed: rejected. An empty list
        // admits nobody.
        assert_eq!(
            entry_access(0, Some(&[Some(REQUIREMENT_FAILED)])),
            Access::Rejected
        );
        assert_eq!(entry_access(0, Some(&[])), Access::Rejected);
        // A requirement that could not be read or checked: unknown.
        assert_eq!(
            entry_access(0, Some(&[Some(REQUIREMENT_FAILED), None])),
            Access::Indeterminate
        );
        assert_eq!(entry_access(0, Some(&[Some(-1)])), Access::Indeterminate);

        assert_eq!(
            list_access([Access::Rejected, Access::Allowed]),
            Access::Allowed
        );
        assert_eq!(
            list_access([Access::Rejected, Access::Rejected]),
            Access::Rejected
        );
        assert_eq!(
            list_access([Access::Rejected, Access::Indeterminate]),
            Access::Indeterminate
        );
        assert_eq!(list_access([]), Access::Indeterminate);
    }

    /// Uses only a disposable keychain, explicitly passed in every query. Does
    /// not alter the user's search list, default keychain, or login keychain.
    #[test]
    #[ignore = "native isolated Keychain fixture"]
    fn isolated_keychain_metadata_revision_and_locked_no_ui() {
        #[link(name = "Security", kind = "framework")]
        unsafe extern "C" {
            fn SecKeychainCreate(
                path: *const c_char,
                password_length: u32,
                password: Ref,
                prompt: u8,
                access: Ref,
                keychain: *mut Ref,
            ) -> i32;
            fn SecKeychainLock(keychain: Ref) -> i32;
            fn SecKeychainUnlock(
                keychain: Ref,
                length: u32,
                password: Ref,
                use_password: u8,
            ) -> i32;
            fn SecKeychainDelete(keychain: Ref) -> i32;
            fn SecKeychainAddGenericPassword(
                keychain: Ref,
                service_length: u32,
                service: *const u8,
                account_length: u32,
                account: *const u8,
                password_length: u32,
                password: Ref,
                item: *mut Ref,
            ) -> i32;
            fn SecKeychainItemModifyAttributesAndData(
                item: Ref,
                attributes: Ref,
                length: u32,
                data: Ref,
            ) -> i32;
            fn SecKeychainCopySearchList(result: *mut Ref) -> i32;
        }
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            fn CFEqual(left: Ref, right: Ref) -> u8;
        }
        fn search_list() -> Owned {
            let mut list = std::ptr::null();
            assert_eq!(unsafe { SecKeychainCopySearchList(&mut list) }, 0);
            Owned::new(list).unwrap()
        }
        let original_search_list = search_list();
        let temp = tempfile::tempdir().unwrap();
        let path =
            std::ffi::CString::new(temp.path().join("fixture.keychain").to_str().unwrap()).unwrap();
        let password = b"isolated-fixture-password";
        let mut keychain = std::ptr::null();
        // Apple's StorageManager::shouldAddToSearchList explicitly excludes
        // private keychains; this fixture is neither login nor System.
        assert_eq!(
            unsafe {
                SecKeychainCreate(
                    path.as_ptr(),
                    password.len() as u32,
                    password.as_ptr().cast(),
                    0,
                    std::ptr::null(),
                    &mut keychain,
                )
            },
            0
        );
        struct Cleanup(Owned);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                unsafe {
                    SecKeychainDelete(self.0.0);
                }
            }
        }
        let keychain = Cleanup(Owned::new(keychain).unwrap());
        let list = array(keychain.0.0).unwrap();
        assert_ne!(
            unsafe { CFEqual(original_search_list.0, search_list().0) },
            0
        );
        let service = "TraceCommons-Disposable-Claude-Fixture";
        let account = b"fixture-account";
        let payload = b"synthetic-payload-1";
        let mut item = std::ptr::null();
        assert_eq!(
            unsafe {
                SecKeychainAddGenericPassword(
                    keychain.0.0,
                    service.len() as u32,
                    service.as_ptr(),
                    account.len() as u32,
                    account.as_ptr(),
                    payload.len() as u32,
                    payload.as_ptr().cast(),
                    &mut item,
                )
            },
            0
        );
        let item = Owned::new(item).unwrap();
        // The creating process is the item's trusted application.
        let context = NoUiContext::new().unwrap();
        let found = metadata(service, Some(list.0), &context).unwrap().unwrap();
        // Runs the whole access-list walk over FFI. Whether an ad-hoc test
        // binary is admitted depends on the partition its creation recorded,
        // which this fixture has not been run to observe; no outcome is
        // asserted.
        let _ = silent_access(
            found.persistent_ref().unwrap(),
            Some(list.0),
            &context,
            Subject::ThisProcess,
        );
        let before = found.revision().unwrap();
        assert_eq!(
            read_in(service, Some(list.0), true).unwrap().unwrap(),
            b"synthetic-payload-1"
        );
        // The native store's modification clock may have one-second precision.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let payload = b"synthetic-payload-2";
        assert_eq!(
            unsafe {
                SecKeychainItemModifyAttributesAndData(
                    item.0,
                    std::ptr::null(),
                    payload.len() as u32,
                    payload.as_ptr().cast(),
                )
            },
            0
        );
        let after = metadata(service, Some(list.0), &context)
            .unwrap()
            .unwrap()
            .revision()
            .unwrap();
        // An in-place write moves the content, not the item.
        assert_ne!(before.content, after.content);
        assert_eq!(before.item, after.item);
        assert!(
            metadata("different-exact-profile", Some(list.0), &context)
                .unwrap()
                .is_none()
        );
        assert_eq!(unsafe { SecKeychainLock(keychain.0.0) }, 0);
        let started = std::time::Instant::now();
        let locked = metadata(service, Some(list.0), &context);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        // A locked store may expose attributes or report interaction required;
        // neither outcome implies that decrypting its secret is authorized.
        assert!(locked.is_ok() || matches!(locked, Err(INTERACTION_REQUIRED)));
        assert_eq!(
            unsafe {
                SecKeychainUnlock(
                    keychain.0.0,
                    password.len() as u32,
                    password.as_ptr().cast(),
                    1,
                )
            },
            0
        );
        drop(item);
        drop(list);
        drop(keychain);
        assert_ne!(
            unsafe { CFEqual(original_search_list.0, search_list().0) },
            0
        );
    }

    /// An item written by `/usr/bin/security`, as Claude Code writes its own,
    /// trusts the tool and not this test binary. A read without UI then goes
    /// through the tool and returns the exact payload, hex-printed or not.
    /// Uses only a disposable keychain named in every command and query.
    #[test]
    #[ignore = "native isolated Keychain fixture"]
    fn a_tool_written_item_is_read_silently_through_the_tool() {
        #[link(name = "Security", kind = "framework")]
        unsafe extern "C" {
            fn SecKeychainOpen(path: *const c_char, keychain: *mut Ref) -> i32;
        }
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("tool.keychain-db");
        let tool = |args: &[&str]| {
            let status = std::process::Command::new(SECURITY_TOOL)
                .args(args)
                .arg(&path)
                .stdout(std::process::Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "{args:?}");
        };
        tool(&["create-keychain", "-p", "isolated-fixture-password"]);
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::process::Command::new(SECURITY_TOOL)
                    .arg("delete-keychain")
                    .arg(&self.0)
                    .status();
            }
        }
        let _cleanup = Cleanup(path.clone());
        tool(&["unlock-keychain", "-p", "isolated-fixture-password"]);
        let service = "TraceCommons-Disposable-Tool-Fixture";
        let pretty = "{\n\t\"claudeAiOauth\": {}\n}";
        tool(&[
            "add-generic-password",
            "-s",
            service,
            "-a",
            "fixture-account",
            "-w",
            pretty,
        ]);
        let c_path = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        let mut keychain = std::ptr::null();
        assert_eq!(
            unsafe { SecKeychainOpen(c_path.as_ptr(), &mut keychain) },
            0
        );
        let keychain = Owned::new(keychain).unwrap();
        let list = array(keychain.0).unwrap();
        let context = NoUiContext::new().unwrap();
        let found = metadata(service, Some(list.0), &context).unwrap().unwrap();
        let reference = found.persistent_ref().unwrap();
        // A file keychain made by the tool keeps no partition list (setting
        // one succeeds and stores nothing), so only the decrypt list is
        // observable here; the partition rule is the table test above.
        let (_access, acls) = access_lists(reference, Some(list.0), &context).unwrap();
        let copy = copy_requirement().unwrap();
        // Rejected for a signed binary; an unsigned test binary's check
        // cannot finish, which is indeterminate. Neither admits it.
        assert_ne!(
            decrypt_access(&acls, Subject::ThisProcess, copy),
            Access::Allowed
        );
        assert_eq!(
            decrypt_access(&acls, Subject::SecurityTool, copy),
            Access::Allowed
        );
        // The tool returns the exact payload, here printed as hex.
        assert_eq!(
            security_tool_read(service, Some("fixture-account"), Some(path.as_path())).unwrap(),
            pretty.as_bytes()
        );
        assert_eq!(
            security_tool_read(service, Some("other-account"), Some(path.as_path())),
            Err(INTERACTION_REQUIRED)
        );
        // Without a readable partition list the silent read fails closed.
        let read = read_with_account(
            service,
            Some("fixture-account"),
            Some(list.0),
            Some(path.as_path()),
            false,
            &context,
        );
        assert_eq!(read, Err(INTERACTION_REQUIRED));
        // Another account under the same service is not this item.
        assert_eq!(
            read_with_account(
                service,
                Some("other-account"),
                Some(list.0),
                Some(path.as_path()),
                false,
                &context,
            ),
            Ok(None)
        );
    }
}
