use super::bridge::scoped_jni;
use anyhow::{Context, Result};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JObject},
};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct JavaResource {
    pub(super) vm: Arc<JavaVM>,
    pub(super) object: GlobalRef,
}

impl JavaResource {
    pub(super) fn call<T>(
        &self,
        operation: &'static str,
        action: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<T>,
    ) -> Result<T> {
        let mut env = self.vm.attach_current_thread().context(operation)?;
        scoped_jni(&mut env, operation, |env| action(env, self.object.as_obj()))
    }
}
