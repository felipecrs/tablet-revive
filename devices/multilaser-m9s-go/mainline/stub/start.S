/*
 * Bring-up stub, prepended to the kernel image (1 KiB, then the zImage with its device tree).
 * The vendor bootloader jumps here with r0 = 0, r1 = machine type, r2 = its device tree.
 *
 * 1. Leaves a breadcrumb in the ramoops console zone. The kernel's own log replaces it once its
 *    ramoops driver starts, so a breadcrumb that survives means the kernel died before that.
 * 2. Arms the watchdog (16 s, resets the whole system).
 * 3. Starts the hang watcher on the arisc, the A50's OpenRISC power coprocessor (watch-arisc.S):
 *    copies it into the arisc's SRAM and makes the firmware's poll loop call it. The watcher feeds
 *    the watchdog, and WATCH_SECONDS later runs the firmware's crash dump: the RAM goes to
 *    self-refresh, the tablet resets, and Android shows the ramoops log as
 *    /sys/fs/pstore/console-ramoops-0. A kernel hung on any or all of the four cores cannot stop
 *    it. A kernel that reboots earlier makes the same request itself.
 *    If the watcher does not take its first deadline, the stub asks for the crash dump itself, so
 *    Android shows that in the log (and the watchdog resets the tablet if even that fails).
 * 4. Jumps into the kernel (the zImage follows this stub at 0x400) with r0-r2 as received.
 *
 * The deadline can be moved while the system runs (`tablet-revive kexec` does, so a new kernel
 * that hangs resets within seconds): write the seconds from now to MAILBOX + 4, then "DEAD" to
 * MAILBOX.
 */
#ifndef WATCH_SECONDS
#define WATCH_SECONDS	45
#endif
#define RAMOOPS_CONSOLE	0x48126000
#define WDT_BASE	0x030090a0
#define MAILBOX		0x7fffff00	/* in the reserved top 8 KiB */
#define DEAD		0x44414544

/* the arisc's SRAM, and in its firmware: the poll loop's call, a free area, the crash dump */
#define ARISC_SRAM	0x00100000
#define ARISC_HOOK	0xfd68
#define ARISC_WATCH	0x3000
#define ARISC_DUMP	0x11288
#define HOOK_ORIG	0x07ffff6a	/* l.jal 0xfb10 */
#define HOOK_JUMP	(0x04000000 | (((ARISC_WATCH - ARISC_HOOK) >> 2) & 0x03ffffff)) /* l.jal */
#define DUMP_ORIG	0x18800001	/* the crash dump's first instruction */

	.syntax unified
	.arm
	.global _start
_start:
	mov	r8, r0
	mov	r9, r1
	mov	r10, r2
	cpsid	if

	adr	r5, msg
	bl	breadcrumb

	ldr	r0, =WDT_BASE
	ldr	r1, =0x16aa0001		@ config: reset the whole system
	str	r1, [r0, #0x14]
	ldr	r1, =0x16aa00b1		@ mode: enable, interval 11 (16 s)
	str	r1, [r0, #0x18]

	@ only patch the firmware these addresses belong to
	ldr	r4, =(ARISC_SRAM + ARISC_HOOK)
	ldr	r5, =(ARISC_SRAM + ARISC_DUMP)
	ldr	r0, [r4]
	ldr	r1, [r5]
	ldr	r2, =HOOK_ORIG
	ldr	r3, =DUMP_ORIG
	cmp	r0, r2
	cmpeq	r1, r3
	bne	fail

	adr	r5, arisc
	adr	r6, arisc_end
	ldr	r7, =(ARISC_SRAM + ARISC_WATCH)
1:	ldr	r0, [r5], #4
	str	r0, [r7], #4
	cmp	r5, r6
	blo	1b

	ldr	r0, =MAILBOX
	ldr	r1, =WATCH_SECONDS
	str	r1, [r0, #4]
	ldr	r1, =DEAD
	str	r1, [r0]
	dsb
	ldr	r1, =HOOK_JUMP
	str	r1, [r4]		@ the poll loop now calls the watcher
	dsb

	mrrc	p15, 0, r4, r5, c14	@ CNTPCT: wait up to 1 s for the watcher to take the mailbox
	ldr	r6, =24000000
	adds	r6, r4, r6
	adc	r7, r5, #0
2:	ldr	r1, [r0]
	cmp	r1, #0
	beq	boot
	mrrc	p15, 0, r4, r5, c14
	subs	r1, r4, r6
	sbcs	r1, r5, r7
	blo	2b

fail:	adr	r5, failed
	bl	breadcrumb
	dsb
	ldr	r0, =0x83000095		@ firmware crash dump request
	mov	r1, #0
	mov	r2, #0
	mov	r3, #0
	.inst	0xe1600070		@ smc #0
3:	wfi
	b	3b

boot:	mov	r0, #0
	mov	r1, r9
	mov	r2, r10
	adr	r4, _start
	add	pc, r4, #0x400

/* puts the string at r5 in the console zone; uses r0, r4-r6 */
breadcrumb:
	ldr	r4, =RAMOOPS_CONSOLE
	add	r6, r4, #12
1:	ldrb	r0, [r5], #1
	cmp	r0, #0
	strbne	r0, [r6], #1
	bne	1b
	sub	r6, r6, r4
	sub	r6, r6, #12
	mov	r0, #0
	str	r0, [r4, #4]		@ start
	str	r6, [r4, #8]		@ size
	ldr	r0, =0x43474244		@ "DBGC": the buffer is valid
	str	r0, [r4]
	bx	lr

msg:	.asciz	"STUB: ran before the kernel; starting the arisc watcher\n"
failed:	.asciz	"STUB: the arisc watcher did not start\n"
	.balign 4
	.ltorg

arisc:	.incbin	"watch-arisc.bin"
arisc_end:

	.org	0x400
