/*
 * Bring-up stub, prepended to the kernel image (1 KiB, then the zImage with its device tree).
 * The vendor bootloader jumps here with r0 = 0, r1 = machine type, r2 = its device tree.
 *
 * 1. Leaves a breadcrumb in the ramoops console zone. The kernel's own log replaces it once its
 *    ramoops driver starts, so a breadcrumb that survives means the kernel died before that.
 * 2. Arms the watchdog (16 s, resets the whole system). The kernel's watchdog driver feeds it once
 *    it starts, so it catches an early hang and a hang of all four cores at once.
 * 3. Writes the test loop's first deadline into the mailbox: the kernel (a50-crashdump.c, in
 *    patches/test/) panics WATCH_SECONDS after it starts, and the panic resets through the
 *    firmware's crash dump, which keeps the log.
 * 4. Writes the registers of the table that `tablet-revive scrub` appends to the image, if the word
 *    at 0x3fc names one (its offset from _start): a nonce, a count, then address, mask and value
 *    for each. It first stores what each register held at SNAPSHOT (nonce, count, values), so the
 *    test kernel can tell what it would have inherited.
 * 5. Jumps into the kernel (the zImage follows this stub at 0x400) with r0-r2 as received.
 *
 * With FASTBOOT_ON_RESET, for a kernel flashed into `boot`: before anything else, it sets the flag
 * that makes the bootloader stay in fastboot on the next reset. Only a system that came up clears
 * it, so every crash or hang before that ends in fastboot, where a PC can put Android back.
 *
 * To move the deadline while the system runs (`tablet-revive kexec` does), write the seconds from
 * now to MAILBOX + 4, then "DEAD" to MAILBOX.
 */
#ifndef WATCH_SECONDS
#define WATCH_SECONDS	45
#endif
#define RAMOOPS_CONSOLE	0x48126000
#define WDT_BASE	0x030090a0
#define MAILBOX		0x7fffff00	/* in the reserved top 8 KiB */
#define DEAD		0x44414544
#define BOOT_FLAG	0x07000118	/* an RTC word the bootloader reads; it survives a reset */
#define FASTBOOT	0x5f
#define SNAPSHOT	0x7fffe000	/* also in the reserved top 8 KiB */

	.syntax unified
	.arm
	.global _start
_start:
	cpsid	if

#ifdef FASTBOOT_ON_RESET
	ldr	r3, =BOOT_FLAG
	mov	r4, #FASTBOOT
	str	r4, [r3]
	dsb
#endif

	@ the string into the console zone, then its header
	ldr	r4, =RAMOOPS_CONSOLE
	add	r6, r4, #12
	adr	r5, msg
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

	ldr	r3, =WDT_BASE
	ldr	r4, =0x16aa0001		@ config: reset the whole system
	str	r4, [r3, #0x14]
	ldr	r4, =0x16aa00b1		@ mode: enable, interval 11 (16 s)
	str	r4, [r3, #0x18]

	ldr	r3, =MAILBOX
	ldr	r4, =WATCH_SECONDS
	str	r4, [r3, #4]
	ldr	r4, =DEAD
	str	r4, [r3]
	dsb

	@ the scrub table, after the watchdog: a write that hangs the bus still resets the tablet
	adr	r4, _start
	ldr	r5, [r4, #0x3fc]
	cmp	r5, #0
	beq	4f
	add	r5, r4, r5
	ldr	r3, =SNAPSHOT
	ldmia	r5!, {r6, r7}		@ nonce, count
	str	r7, [r3, #4]
	add	r8, r3, #8
2:	cmp	r7, #0
	beq	3f
	ldmia	r5!, {r9, r10, r11}	@ address, mask, value
	ldr	r12, [r9]
	str	r12, [r8], #4		@ what it held
	cmp	r10, #0			@ no mask: read only
	bicne	r12, r12, r10
	andne	r11, r11, r10
	orrne	r12, r12, r11
	strne	r12, [r9]
	dsb
	sub	r7, r7, #1
	b	2b
3:	str	r6, [r3]		@ the nonce last: the snapshot is whole
	dsb

4:	mov	r0, #0
	adr	r4, _start
	add	pc, r4, #0x400

msg:	.asciz	"STUB: ran before the kernel\n"
	.balign 4
	.ltorg

	.org	0x3fc
	.word	0			@ offset of the scrub table, patched by tablet-revive

	.org	0x400
