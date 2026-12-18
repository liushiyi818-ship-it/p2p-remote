//! Minimal hand-written JNI (C ABI) bindings used by the Android `AudioTrack` backend.
//!
//! Function-table slots follow the standard `jni.h` layout (stable since JDK 1.1);
//! only the entries required by the audio player are exposed. [`JniEnv`] and [`JavaVm`]
//! wrap raw `JNIEnv*` / `JavaVM*` pointers passed across the JNI boundary.

use std::ffi::{c_char, c_void};
use std::ptr::null_mut;

pub type JObject = *mut c_void;
pub type JClass = *mut c_void;
pub type JMethodId = *mut c_void;

pub const JNI_OK: i32 = 0;
pub const JNI_EDETACHED: i32 = -2;
pub const JNI_VERSION_1_6: i32 = 0x0001_0006;

// `JNINativeInterface_` slot indices (jni.h).
const IDX_FIND_CLASS: usize = 6;
const IDX_EXCEPTION_CLEAR: usize = 17;
const IDX_NEW_GLOBAL_REF: usize = 21;
const IDX_DELETE_GLOBAL_REF: usize = 22;
const IDX_DELETE_LOCAL_REF: usize = 23;
const IDX_NEW_OBJECT_A: usize = 30;
const IDX_GET_METHOD_ID: usize = 33;
const IDX_CALL_INT_METHOD_A: usize = 51;
const IDX_CALL_VOID_METHOD_A: usize = 63;
const IDX_GET_STATIC_METHOD_ID: usize = 113;
const IDX_CALL_STATIC_INT_METHOD_A: usize = 131;
const IDX_GET_JAVA_VM: usize = 219;
const IDX_EXCEPTION_CHECK: usize = 228;
const IDX_NEW_DIRECT_BYTE_BUFFER: usize = 229;

// `JNIInvokeInterface_` slot indices (jni.h).
const VM_IDX_ATTACH_CURRENT_THREAD: usize = 4;
const VM_IDX_DETACH_CURRENT_THREAD: usize = 5;
const VM_IDX_GET_ENV: usize = 6;

/// `jvalue` (8-byte C union used by the `*A` JNI call variants).
#[repr(C)]
#[derive(Clone, Copy)]
pub union JValue {
    pub z: u8,
    pub i: i32,
    pub j: i64,
    pub l: JObject,
}

impl JValue {
    pub fn int(value: i32) -> Self {
        Self { i: value }
    }

    pub fn object(value: JObject) -> Self {
        Self { l: value }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JniError {
    Exception,
    Null,
    Status(i32),
}

impl std::fmt::Display for JniError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exception => write!(f, "JNI exception pending"),
            Self::Null => write!(f, "JNI call returned null"),
            Self::Status(rc) => write!(f, "JNI status {rc}"),
        }
    }
}

impl std::error::Error for JniError {}

/// `JNIEnv*`: pointer to the current thread's JNI function-table pointer.
#[derive(Clone, Copy)]
pub struct JniEnv {
    raw: *mut *const c_void,
}

impl JniEnv {
    pub fn null() -> Self {
        Self { raw: null_mut() }
    }

    /// # Safety
    /// `raw` must be a valid `JNIEnv*` for the current thread.
    pub unsafe fn from_raw(raw: *mut c_void) -> Self {
        Self { raw: raw.cast() }
    }

    pub fn is_null(self) -> bool {
        self.raw.is_null()
    }

    pub fn as_raw(self) -> *mut c_void {
        self.raw.cast()
    }

    unsafe fn function(&self, index: usize) -> *const c_void {
        let table = *self.raw;
        *table.cast::<*const c_void>().add(index)
    }

    unsafe fn check_null(&self, value: JObject) -> Result<JObject, JniError> {
        if self.exception_check() {
            self.exception_clear();
            return Err(JniError::Exception);
        }
        if value.is_null() {
            Err(JniError::Null)
        } else {
            Ok(value)
        }
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*` for the current thread.
    pub unsafe fn exception_check(&self) -> bool {
        let f: unsafe extern "system" fn(*mut *const c_void) -> u8 =
            std::mem::transmute(self.function(IDX_EXCEPTION_CHECK));
        f(self.raw) != 0
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*` for the current thread.
    pub unsafe fn exception_clear(&self) {
        let f: unsafe extern "system" fn(*mut *const c_void) =
            std::mem::transmute(self.function(IDX_EXCEPTION_CLEAR));
        f(self.raw);
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `name` must be a NUL-terminated JNI class descriptor.
    pub unsafe fn find_class(&self, name: &[u8]) -> Result<JClass, JniError> {
        debug_assert_eq!(name.last(), Some(&0));
        let f: unsafe extern "system" fn(*mut *const c_void, *const c_char) -> JClass =
            std::mem::transmute(self.function(IDX_FIND_CLASS));
        let value = f(self.raw, name.as_ptr().cast());
        self.check_null(value)
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `class`, `name` and `sig` must be valid JNI references.
    pub unsafe fn get_method_id(
        &self,
        class: JClass,
        name: &[u8],
        sig: &[u8],
    ) -> Result<JMethodId, JniError> {
        debug_assert_eq!(name.last(), Some(&0));
        debug_assert_eq!(sig.last(), Some(&0));
        let f: unsafe extern "system" fn(
            *mut *const c_void,
            JClass,
            *const c_char,
            *const c_char,
        ) -> JMethodId = std::mem::transmute(self.function(IDX_GET_METHOD_ID));
        let value = f(self.raw, class, name.as_ptr().cast(), sig.as_ptr().cast());
        self.check_null(value)
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `class`, `name` and `sig` must be valid JNI references.
    pub unsafe fn get_static_method_id(
        &self,
        class: JClass,
        name: &[u8],
        sig: &[u8],
    ) -> Result<JMethodId, JniError> {
        debug_assert_eq!(name.last(), Some(&0));
        debug_assert_eq!(sig.last(), Some(&0));
        let f: unsafe extern "system" fn(
            *mut *const c_void,
            JClass,
            *const c_char,
            *const c_char,
        ) -> JMethodId = std::mem::transmute(self.function(IDX_GET_STATIC_METHOD_ID));
        let value = f(self.raw, class, name.as_ptr().cast(), sig.as_ptr().cast());
        self.check_null(value)
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `args` must match the constructor signature.
    pub unsafe fn new_object(
        &self,
        class: JClass,
        ctor: JMethodId,
        args: &mut [JValue],
    ) -> Result<JObject, JniError> {
        let f: unsafe extern "system" fn(
            *mut *const c_void,
            JClass,
            JMethodId,
            *const JValue,
        ) -> JObject = std::mem::transmute(self.function(IDX_NEW_OBJECT_A));
        let value = f(self.raw, class, ctor, args.as_ptr());
        self.check_null(value)
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `obj` and `method` must be valid JNI references.
    pub unsafe fn call_int_method(
        &self,
        obj: JObject,
        method: JMethodId,
        args: &mut [JValue],
    ) -> Result<i32, JniError> {
        let f: unsafe extern "system" fn(
            *mut *const c_void,
            JObject,
            JMethodId,
            *const JValue,
        ) -> i32 = std::mem::transmute(self.function(IDX_CALL_INT_METHOD_A));
        let value = f(self.raw, obj, method, args.as_ptr());
        if self.exception_check() {
            self.exception_clear();
            return Err(JniError::Exception);
        }
        Ok(value)
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `class` and `method` must be valid JNI references.
    pub unsafe fn call_static_int_method(
        &self,
        class: JClass,
        method: JMethodId,
        args: &mut [JValue],
    ) -> Result<i32, JniError> {
        let f: unsafe extern "system" fn(
            *mut *const c_void,
            JClass,
            JMethodId,
            *const JValue,
        ) -> i32 = std::mem::transmute(self.function(IDX_CALL_STATIC_INT_METHOD_A));
        let value = f(self.raw, class, method, args.as_ptr());
        if self.exception_check() {
            self.exception_clear();
            return Err(JniError::Exception);
        }
        Ok(value)
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `obj` and `method` must be valid JNI references.
    pub unsafe fn call_void_method(
        &self,
        obj: JObject,
        method: JMethodId,
        args: &mut [JValue],
    ) -> Result<(), JniError> {
        let f: unsafe extern "system" fn(*mut *const c_void, JObject, JMethodId, *const JValue) =
            std::mem::transmute(self.function(IDX_CALL_VOID_METHOD_A));
        f(self.raw, obj, method, args.as_ptr());
        if self.exception_check() {
            self.exception_clear();
            return Err(JniError::Exception);
        }
        Ok(())
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `obj` must be a valid local or global JNI reference.
    pub unsafe fn new_global_ref(&self, obj: JObject) -> Result<JObject, JniError> {
        let f: unsafe extern "system" fn(*mut *const c_void, JObject) -> JObject =
            std::mem::transmute(self.function(IDX_NEW_GLOBAL_REF));
        let value = f(self.raw, obj);
        self.check_null(value)
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `obj` must be a valid global JNI reference.
    pub unsafe fn delete_global_ref(&self, obj: JObject) {
        if obj.is_null() {
            return;
        }
        let f: unsafe extern "system" fn(*mut *const c_void, JObject) =
            std::mem::transmute(self.function(IDX_DELETE_GLOBAL_REF));
        f(self.raw, obj);
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `obj` must be a valid local JNI reference.
    pub unsafe fn delete_local_ref(&self, obj: JObject) {
        if obj.is_null() {
            return;
        }
        let f: unsafe extern "system" fn(*mut *const c_void, JObject) =
            std::mem::transmute(self.function(IDX_DELETE_LOCAL_REF));
        f(self.raw, obj);
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*`; `address` must remain valid while the returned buffer is used.
    pub unsafe fn new_direct_byte_buffer(
        &self,
        address: *mut c_void,
        capacity: i64,
    ) -> Result<JObject, JniError> {
        let f: unsafe extern "system" fn(*mut *const c_void, *mut c_void, i64) -> JObject =
            std::mem::transmute(self.function(IDX_NEW_DIRECT_BYTE_BUFFER));
        let value = f(self.raw, address, capacity);
        self.check_null(value)
    }

    /// # Safety
    /// `self` must be a valid `JNIEnv*` for the current thread.
    pub unsafe fn get_java_vm(&self) -> Result<JavaVm, JniError> {
        let f: unsafe extern "system" fn(*mut *const c_void, *mut *mut c_void) -> i32 =
            std::mem::transmute(self.function(IDX_GET_JAVA_VM));
        let mut vm: *mut c_void = null_mut();
        let rc = f(self.raw, &mut vm);
        if rc != JNI_OK || vm.is_null() {
            Err(JniError::Status(rc))
        } else {
            Ok(JavaVm::from_raw(vm))
        }
    }
}

/// `JavaVM*`: pointer to the process-wide JNI invocation table pointer.
#[derive(Clone, Copy)]
pub struct JavaVm {
    raw: *mut *const c_void,
}

impl JavaVm {
    /// # Safety
    /// `raw` must be a valid `JavaVM*` kept alive for the lifetime of the process.
    pub unsafe fn from_raw(raw: *mut c_void) -> Self {
        Self { raw: raw.cast() }
    }

    pub fn is_null(self) -> bool {
        self.raw.is_null()
    }

    pub fn as_raw(self) -> *mut c_void {
        self.raw.cast()
    }

    unsafe fn function(&self, index: usize) -> *const c_void {
        let table = *self.raw;
        *table.cast::<*const c_void>().add(index)
    }

    /// # Safety
    /// `self` must be a valid `JavaVM*`; `out_env` must be a valid pointer.
    pub unsafe fn get_env(&self, version: i32, out_env: &mut *mut c_void) -> i32 {
        let f: unsafe extern "system" fn(*mut *const c_void, *mut *mut c_void, i32) -> i32 =
            std::mem::transmute(self.function(VM_IDX_GET_ENV));
        f(self.raw, out_env, version)
    }

    /// # Safety
    /// `self` must be a valid `JavaVM*`; `out_env` must be a valid pointer.
    pub unsafe fn attach_current_thread(&self, out_env: &mut *mut c_void) -> i32 {
        let f: unsafe extern "system" fn(*mut *const c_void, *mut *mut c_void, *mut c_void) -> i32 =
            std::mem::transmute(self.function(VM_IDX_ATTACH_CURRENT_THREAD));
        f(self.raw, out_env, null_mut())
    }

    /// # Safety
    /// `self` must be a valid `JavaVM*`.
    pub unsafe fn detach_current_thread(&self) -> i32 {
        let f: unsafe extern "system" fn(*mut *const c_void) -> i32 =
            std::mem::transmute(self.function(VM_IDX_DETACH_CURRENT_THREAD));
        f(self.raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static LAST_CALL: AtomicUsize = AtomicUsize::new(0);
    const FAKE_CLASS: usize = 0x1001;
    const FAKE_METHOD: usize = 0x2002;
    const FAKE_OBJECT: usize = 0x3003;
    const FAKE_GLOBAL: usize = 0x4004;
    const FAKE_BUFFER: usize = 0x5005;
    const FAKE_VM: usize = 0x6006;
    const FAKE_ENV: usize = 0x7007;

    unsafe extern "system" fn stub_find_class(
        env: *mut *const c_void,
        name: *const c_char,
    ) -> JObject {
        assert!(!env.is_null());
        assert!(!name.is_null());
        let bytes = std::ffi::CStr::from_ptr(name).to_bytes();
        assert_eq!(bytes, b"android/media/AudioTrack");
        LAST_CALL.store(IDX_FIND_CLASS, Ordering::SeqCst);
        FAKE_CLASS as JObject
    }

    unsafe extern "system" fn stub_get_method_id(
        _env: *mut *const c_void,
        class: JClass,
        _name: *const c_char,
        _sig: *const c_char,
    ) -> JMethodId {
        assert_eq!(class as usize, FAKE_CLASS);
        FAKE_METHOD as JMethodId
    }

    unsafe extern "system" fn stub_get_static_method_id(
        _env: *mut *const c_void,
        class: JClass,
        _name: *const c_char,
        _sig: *const c_char,
    ) -> JMethodId {
        assert_eq!(class as usize, FAKE_CLASS);
        FAKE_METHOD as JMethodId
    }

    unsafe extern "system" fn stub_new_object(
        _env: *mut *const c_void,
        class: JClass,
        ctor: JMethodId,
        args: *const JValue,
    ) -> JObject {
        assert_eq!(class as usize, FAKE_CLASS);
        assert_eq!(ctor as usize, FAKE_METHOD);
        assert!(!args.is_null());
        LAST_CALL.store(IDX_NEW_OBJECT_A, Ordering::SeqCst);
        FAKE_OBJECT as JObject
    }

    unsafe extern "system" fn stub_call_int(
        _env: *mut *const c_void,
        obj: JObject,
        method: JMethodId,
        args: *const JValue,
    ) -> i32 {
        assert_eq!(obj as usize, FAKE_OBJECT);
        assert_eq!(method as usize, FAKE_METHOD);
        assert!(!args.is_null());
        LAST_CALL.store(IDX_CALL_INT_METHOD_A, Ordering::SeqCst);
        42
    }

    unsafe extern "system" fn stub_call_void(
        _env: *mut *const c_void,
        obj: JObject,
        method: JMethodId,
        args: *const JValue,
    ) {
        assert_eq!(obj as usize, FAKE_OBJECT);
        assert_eq!(method as usize, FAKE_METHOD);
        assert!(!args.is_null());
        LAST_CALL.store(IDX_CALL_VOID_METHOD_A, Ordering::SeqCst);
    }

    unsafe extern "system" fn stub_call_static_int(
        _env: *mut *const c_void,
        class: JClass,
        method: JMethodId,
        args: *const JValue,
    ) -> i32 {
        assert_eq!(class as usize, FAKE_CLASS);
        assert_eq!(method as usize, FAKE_METHOD);
        assert!(!args.is_null());
        LAST_CALL.store(IDX_CALL_STATIC_INT_METHOD_A, Ordering::SeqCst);
        4096
    }

    unsafe extern "system" fn stub_new_global_ref(
        _env: *mut *const c_void,
        obj: JObject,
    ) -> JObject {
        assert_eq!(obj as usize, FAKE_OBJECT);
        FAKE_GLOBAL as JObject
    }

    unsafe extern "system" fn stub_delete_global_ref(_env: *mut *const c_void, obj: JObject) {
        assert_eq!(obj as usize, FAKE_GLOBAL);
    }

    unsafe extern "system" fn stub_delete_local_ref(_env: *mut *const c_void, obj: JObject) {
        assert!(obj as usize == FAKE_OBJECT || obj as usize == FAKE_BUFFER);
        LAST_CALL.store(IDX_DELETE_LOCAL_REF, Ordering::SeqCst);
    }

    unsafe extern "system" fn stub_exception_check(_env: *mut *const c_void) -> u8 {
        0
    }

    unsafe extern "system" fn stub_exception_clear(_env: *mut *const c_void) {}

    unsafe extern "system" fn stub_new_direct_byte_buffer(
        _env: *mut *const c_void,
        address: *mut c_void,
        capacity: i64,
    ) -> JObject {
        assert!(!address.is_null());
        assert_eq!(capacity, 16);
        FAKE_BUFFER as JObject
    }

    unsafe extern "system" fn stub_get_java_vm(
        _env: *mut *const c_void,
        vm: *mut *mut c_void,
    ) -> i32 {
        *vm = FAKE_VM as *mut c_void;
        JNI_OK
    }

    unsafe extern "system" fn stub_vm_get_env(
        _vm: *mut *const c_void,
        env: *mut *mut c_void,
        version: i32,
    ) -> i32 {
        assert_eq!(version, JNI_VERSION_1_6);
        *env = FAKE_ENV as *mut c_void;
        JNI_OK
    }

    unsafe extern "system" fn stub_vm_attach(
        _vm: *mut *const c_void,
        env: *mut *mut c_void,
        _args: *mut c_void,
    ) -> i32 {
        *env = FAKE_ENV as *mut c_void;
        JNI_OK
    }

    unsafe extern "system" fn stub_vm_detach(_vm: *mut *const c_void) -> i32 {
        JNI_OK
    }

    fn fake_env_and_table() -> (JniEnv, Vec<*const c_void>, *const c_void) {
        let mut table = vec![std::ptr::null::<c_void>(); 235];
        table[IDX_FIND_CLASS] = stub_find_class as *const c_void;
        table[IDX_EXCEPTION_CLEAR] = stub_exception_clear as *const c_void;
        table[IDX_NEW_GLOBAL_REF] = stub_new_global_ref as *const c_void;
        table[IDX_DELETE_GLOBAL_REF] = stub_delete_global_ref as *const c_void;
        table[IDX_DELETE_LOCAL_REF] = stub_delete_local_ref as *const c_void;
        table[IDX_NEW_OBJECT_A] = stub_new_object as *const c_void;
        table[IDX_GET_METHOD_ID] = stub_get_method_id as *const c_void;
        table[IDX_CALL_INT_METHOD_A] = stub_call_int as *const c_void;
        table[IDX_CALL_VOID_METHOD_A] = stub_call_void as *const c_void;
        table[IDX_GET_STATIC_METHOD_ID] = stub_get_static_method_id as *const c_void;
        table[IDX_CALL_STATIC_INT_METHOD_A] = stub_call_static_int as *const c_void;
        table[IDX_GET_JAVA_VM] = stub_get_java_vm as *const c_void;
        table[IDX_EXCEPTION_CHECK] = stub_exception_check as *const c_void;
        table[IDX_NEW_DIRECT_BYTE_BUFFER] = stub_new_direct_byte_buffer as *const c_void;
        // Table pointer is leaked so the `JNIEnv*` slot stays valid for the test scope.
        let table_ptr = table.as_ptr() as *const c_void;
        let env_slot = Box::leak(Box::new(table_ptr)) as *mut *const c_void;
        let env = unsafe { JniEnv::from_raw(env_slot.cast()) };
        (env, table, table_ptr)
    }

    #[test]
    fn jni_env_dispatch_uses_jni_h_slot_indices() {
        let (env, _table, table_ptr) = fake_env_and_table();
        assert_eq!(unsafe { *env.raw }, table_ptr);

        let class = unsafe { env.find_class(b"android/media/AudioTrack\0") }.unwrap();
        assert_eq!(class as usize, FAKE_CLASS);
        assert_eq!(LAST_CALL.load(Ordering::SeqCst), IDX_FIND_CLASS);

        let method = unsafe { env.get_method_id(class, b"<init>\0", b"(IIIIII)V\0") }.unwrap();
        assert_eq!(method as usize, FAKE_METHOD);
        let static_method =
            unsafe { env.get_static_method_id(class, b"getMinBufferSize\0", b"(III)I\0") }.unwrap();
        assert_eq!(static_method as usize, FAKE_METHOD);

        let mut args = [JValue::int(1), JValue::int(2)];
        let obj = unsafe { env.new_object(class, method, &mut args) }.unwrap();
        assert_eq!(obj as usize, FAKE_OBJECT);
        assert_eq!(LAST_CALL.load(Ordering::SeqCst), IDX_NEW_OBJECT_A);

        assert_eq!(
            unsafe { env.call_int_method(obj, method, &mut args) }.unwrap(),
            42
        );
        assert_eq!(
            unsafe { env.call_static_int_method(class, static_method, &mut args) }.unwrap(),
            4096
        );
        unsafe { env.call_void_method(obj, method, &mut []) }.unwrap();
        assert_eq!(LAST_CALL.load(Ordering::SeqCst), IDX_CALL_VOID_METHOD_A);

        let global = unsafe { env.new_global_ref(obj) }.unwrap();
        assert_eq!(global as usize, FAKE_GLOBAL);
        unsafe {
            env.delete_global_ref(global);
            env.delete_local_ref(obj);
        }

        let mut data = [0u8; 16];
        let buffer =
            unsafe { env.new_direct_byte_buffer(data.as_mut_ptr().cast(), data.len() as i64) }
                .unwrap();
        assert_eq!(buffer as usize, FAKE_BUFFER);
        unsafe { env.delete_local_ref(buffer) };

        let vm = unsafe { env.get_java_vm() }.unwrap();
        assert_eq!(vm.as_raw() as usize, FAKE_VM);
    }

    #[test]
    fn java_vm_table_dispatches_get_env_attach_and_detach() {
        let mut table = [std::ptr::null::<c_void>(); 8];
        table[VM_IDX_ATTACH_CURRENT_THREAD] = stub_vm_attach as *const c_void;
        table[VM_IDX_DETACH_CURRENT_THREAD] = stub_vm_detach as *const c_void;
        table[VM_IDX_GET_ENV] = stub_vm_get_env as *const c_void;
        let table_ptr = table.as_ptr() as *const c_void;
        let vm_slot = Box::leak(Box::new(table_ptr)) as *mut *const c_void;
        let vm = unsafe { JavaVm::from_raw(vm_slot.cast()) };

        let mut env: *mut c_void = null_mut();
        assert_eq!(unsafe { vm.get_env(JNI_VERSION_1_6, &mut env) }, JNI_OK);
        assert_eq!(env as usize, FAKE_ENV);

        let mut attached: *mut c_void = null_mut();
        assert_eq!(unsafe { vm.attach_current_thread(&mut attached) }, JNI_OK);
        assert_eq!(attached as usize, FAKE_ENV);
        assert_eq!(unsafe { vm.detach_current_thread() }, JNI_OK);
    }
}
