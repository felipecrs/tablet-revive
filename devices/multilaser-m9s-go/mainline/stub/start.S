/*
 * Bring-up stub, prepended to the kernel image (1 KiB, then the zImage with its device tree).
 * The vendor bootloader jumps here with r0 = 0, r1 = machine type, r2 = its device tree.
 *
 * 1. Leaves a breadcrumb in the ramoops console zone. The kernel's own log replaces it once its
 *    ramoops driver starts, so a breadcrumb that survives means the kernel died before that.
 * 2. Copies a watcher to the top of RAM (reserved in the device tree) and starts CPU1 on it with
 *    PSCI CPU_ON. The watcher waits WATCH_SECONDS on the arch timer and then makes the firmware's
 *    crash dump request (smc 0x83000095): the RAM goes to self-refresh, the tablet resets, and
 *    Android shows the ramoops log as /sys/fs/pstore/console-ramoops-0. A hung kernel on CPU0
 *    cannot stop it. A kernel that reboots earlier makes the same request itself. Just before
 *    the request the watcher copies the kernel's printk buffer into the ramoops pmsg zone (after
 *    cleaning those cache lines to memory), so the log of a hung kernel is readable from Android.
 *    The stub also arms the watchdog (16 s, resets the whole system) and the watcher feeds it, so
 *    if the watcher never starts, the tablet still resets by itself (the RAM is lost that way).
 * 3. Jumps into the kernel (the zImage follows this stub at 0x400) with r0-r2 as received.
 *
 * The deadline can be moved while the system runs (`tablet-revive kexec` does, so a new kernel
 * that hangs resets within seconds): write the seconds from now to MAILBOX + 4, then "DEAD" to
 * MAILBOX. The stub clears it first, since the RAM keeps old contents across these resets.
 * After a kexec the log copy still points at the first kernel's printk buffer; the new kernel's
 * own ramoops console log is what to read then.
 */
#ifndef WATCH_SECONDS
#define WATCH_SECONDS	45
#endif
/* the kernel's printk buffer (physical address of __log_buf in System.map; build.sh passes it) */
#ifndef LOG_BUF_PHYS
#define LOG_BUF_PHYS	0x40eed504
#endif
#define PMSG_ZONE	0x48146000	/* ramoops pmsg zone; Android shows it as pmsg-ramoops-0 */
#define COPY_BYTES	0x1fff0		/* what fits in the zone after its 12-byte header */
#define RAMOOPS_CONSOLE	0x48126000
#define WATCHER_ADDR	0x7fffe000
#define WDT_BASE	0x030090a0
#define MAILBOX		0x7fffff00	/* in the reserved top 8 KiB, above the watcher */

	.syntax unified
	.arm
	.global _start
_start:
	mov	r8, r0
	mov	r9, r1
	mov	r10, r2
	cpsid	if

	ldr	r4, =RAMOOPS_CONSOLE
	adr	r5, msg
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

	ldr	r0, =WDT_BASE
	ldr	r1, =0x16aa0001		@ config: reset the whole system
	str	r1, [r0, #0x14]
	ldr	r1, =0x16aa00b1		@ mode: enable, interval 11 (16 s)
	str	r1, [r0, #0x18]

	ldr	r0, =MAILBOX
	mov	r1, #0
	str	r1, [r0]

	adr	r5, watcher
	adr	r6, watcher_end
	ldr	r7, =WATCHER_ADDR
	mov	r4, r7
2:	ldr	r0, [r5], #4
	str	r0, [r4], #4
	cmp	r5, r6
	blo	2b
	dsb

	ldr	r0, =0x84000003		@ PSCI CPU_ON (SMC32)
	mov	r1, #1			@ CPU1
	mov	r2, r7
	mov	r3, #0
	.inst	0xe1600070		@ smc #0

	mov	r0, #0
	mov	r1, r9
	mov	r2, r10
	adr	r4, _start
	add	pc, r4, #0x400

msg:
	.asciz	"STUB: ran before the kernel; CPU1 watcher started\n"
	.balign 4
	.ltorg

/* runs on CPU1, MMU and caches off, at WATCHER_ADDR; position independent */
	.balign 4
watcher:
	mrrc	p15, 0, r4, r5, c14	@ CNTPCT at start
	ldr	r6, =((WATCH_SECONDS * 24000000) & 0xffffffff)
	ldr	r9, =((WATCH_SECONDS * 24000000) >> 32)
	adds	r6, r4, r6		@ 64-bit deadline in r9:r6
	adc	r9, r5, r9
	ldr	r7, =WDT_BASE
	ldr	r8, =(0x16aa0000 | (0xa57 << 1) | 1)
3:	str	r8, [r7, #0x10]		@ feed the watchdog
	ldr	r0, =MAILBOX
	ldr	r1, [r0]
	ldr	r2, =0x44414544		@ "DEAD"
	cmp	r1, r2
	bne	7f
	mov	r1, #0
	str	r1, [r0]
	ldr	r1, [r0, #4]		@ seconds from now
	ldr	r2, =24000000
	umull	r2, r3, r1, r2
	mrrc	p15, 0, r0, r1, c14
	adds	r6, r0, r2
	adc	r9, r1, r3
7:
	mrrc	p15, 0, r0, r1, c14
	subs	r2, r0, r6
	sbcs	r2, r1, r9
	blo	3b			@ now < deadline
	str	r8, [r7, #0x10]
	ldr	r4, =LOG_BUF_PHYS
	ldr	r5, =(LOG_BUF_PHYS + COPY_BYTES)
5:	mcr	p15, 0, r4, c7, c10, 1	@ DCCMVAC: write this line back to memory
	add	r4, r4, #64
	cmp	r4, r5
	blo	5b
	dsb
	ldr	r4, =LOG_BUF_PHYS
	ldr	r6, =(PMSG_ZONE + 12)
6:	ldr	r0, [r4], #4
	str	r0, [r6], #4
	cmp	r4, r5
	blo	6b
	ldr	r4, =PMSG_ZONE
	mov	r0, #0
	str	r0, [r4, #4]		@ start
	ldr	r0, =COPY_BYTES
	str	r0, [r4, #8]		@ size
	ldr	r0, =0x43474244		@ "DBGC": the buffer is valid
	str	r0, [r4]
	dsb
	str	r8, [r7, #0x10]
	ldr	r0, =0x83000095		@ firmware crash dump request
	mov	r1, #0
	mov	r2, #0
	mov	r3, #0
	.inst	0xe1600070		@ smc #0
4:	wfi
	b	4b
	.ltorg
watcher_end:

	.org	0x400
