/*
 * Start stub for a kernel loaded over FEL (fel exec at the scratch address, 0x27e00).
 *
 * The boot ROM leaves the CPU in SVC mode with IRQs enabled, MMU and caches off (read from the
 * running boot ROM, see ../README.md), so the kernel needs only IRQs masked and r0 = 0, r1 = machine
 * type (unused with a device tree), r2 = 0. The device tree is appended to the zImage.
 *
 * It arms the watchdog first (16 s, resets the whole system) so a hung kernel always ends in a
 * reset: boot0 then brings the RAM back within a fraction of a second, the pstore ramoops region
 * keeps the kernel log, and Android shows it as /sys/fs/pstore/console-ramoops-0.
 */
	.arm
	.global _start
_start:
	cpsid	if
	ldr	r0, =0x030090a0
	ldr	r1, =0x16aa0001		@ config: reset the whole system
	str	r1, [r0, #0x14]
	ldr	r1, =0x16aa00b1		@ mode: enable, interval 11 (16 s)
	str	r1, [r0, #0x18]
	mov	r0, #0
	mvn	r1, #0
	mov	r2, #0
	ldr	pc, =0x42000000		@ zImage; it decompresses itself to 0x40008000
	.ltorg
