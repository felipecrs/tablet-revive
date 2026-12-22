@ Entry point of the probe: the bootloader jumps here (boot image kernel address 0x40008000).
@ Keeps the registers it was given and hands them to probe_main() in probe.c.
	.section .text.start, "ax"
	.arm
	.global _start
_start:
	cpsid	if
	mov	r4, r0
	mov	r5, r1
	mov	r6, r2
	mrs	r7, cpsr
	ldr	sp, =0x41000000
	mov	r0, r4
	mov	r1, r5
	mov	r2, r6
	mov	r3, r7
	bl	probe_main
1:	wfi
	b	1b
