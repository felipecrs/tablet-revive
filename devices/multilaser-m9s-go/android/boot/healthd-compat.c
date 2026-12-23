// SPDX-License-Identifier: MIT
/*
 * Preloaded into Android 10's healthd under Android 12 (see m9s.rc). It calls a libutils
 * constructor that 12 no longer has, String8(StaticLinkage), which made an empty string: the
 * default constructor does the same.
 */
void _ZN7android7String8C1Ev(void *self);

void _ZN7android7String8C1ENS0_13StaticLinkageE(void *self)
{
	_ZN7android7String8C1Ev(self);
}
