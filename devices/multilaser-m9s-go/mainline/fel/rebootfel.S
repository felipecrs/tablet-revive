/*
 * Runs from FEL (fel exec): sets both FEL flags (the 0x5a byte the vendor kernel's reboot hook writes
 * at 0x07000118, and the 0x5aa5a55a word boot0 compares at 0x07000108), arms the watchdog for a system reset after 1 s, and spins. The tablet comes back
 * in FEL by itself. The byte read back from the flag is left at 0x27f00 for a check.
 */
	.arm
	.global _start
_start:
	cpsid	if
	ldr	r0, =0x07000108
	ldr	r1, =0x5aa5a55a
	str	r1, [r0]
	ldr	r0, =0x07000118
	mov	r1, #0x5a
	str	r1, [r0]
	ldr	r1, [r0]
	ldr	r2, =0x27f00
	str	r1, [r2]
	ldr	r0, =0x030090a0
	ldr	r1, =0x16aa0001		@ config: reset the whole system
	str	r1, [r0, #0x14]
	ldr	r1, =0x16aa0011		@ mode: enable, interval 1 (about 1 s)
	str	r1, [r0, #0x18]
1:	b	1b
	.ltorg
