// SPDX-License-Identifier: MIT
/*
 * Stands in for libskia.so for the camera's libSmileEyeBlink.so, which takes only this compiler
 * helper from it: a 64-bit shift right.
 */
unsigned long long __aeabi_llsr(unsigned long long value, int by)
{
	unsigned int low = value, high = value >> 32;

	if (by >= 32)
		return high >> (by - 32);
	if (by > 0) {
		low = low >> by | high << (32 - by);
		high >>= by;
	}
	return (unsigned long long)high << 32 | low;
}
