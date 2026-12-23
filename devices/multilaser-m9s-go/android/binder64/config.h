/* SPDX-License-Identifier: GPL-2.0 */
/* The stock config selects the old 32-bit protocol; this module speaks the 64-bit one. */
#undef CONFIG_ANDROID_BINDER_IPC_32BIT
#undef CONFIG_ANDROID_BINDER_DEVICES
/* not the built-in driver's names: rename those with binder.devices= to take them over */
#define CONFIG_ANDROID_BINDER_DEVICES "binder64,hwbinder64,vndbinder64"
