	.arm
	.global _start
_start:
	ldr	r0, =0x07000118		@ RTC general-purpose register 6: the bootloader flag
	mov	r1, #0
	str	r1, [r0]
	ldr	r0, =0x030090a0		@ watchdog (sun6i layout)
	ldr	r1, =0x16aa0001		@ cfg: reset the whole system (key bits ignored by older parts)
	str	r1, [r0, #0x14]
	ldr	r1, =0x16aa0011		@ mode: shortest timeout, enabled
	str	r1, [r0, #0x18]
1:	b	1b
