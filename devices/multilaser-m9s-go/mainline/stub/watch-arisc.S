/*
 * The hang watcher of the test loop, run by the arisc: the OpenRISC core the A50 uses for power
 * management. It sits outside the four Cortex-A7 cores, so Linux can have all of them and a kernel
 * that hangs on every one of them still gets reset. start.S copies this into the arisc's SRAM and
 * replaces one call in the vendor firmware's poll loop with a call here. Nothing is written to flash:
 * u-boot loads the firmware afresh at every boot.
 *
 * Each pass: feed the watchdog, take a new deadline from the mailbox ("DEAD" at +0, seconds from
 * now at +4), and when it has passed run the firmware's own crash dump routine, which puts the RAM
 * in self-refresh and resets the tablet, keeping the ramoops log for Android.
 *
 * Addresses of the firmware's code and data are those of this tablet's firmware (scp in the boot
 * package); start.S checks two instructions before it patches anything.
 */
#define MAILBOX		0x7fffff00
#define DEAD		0x44414544	/* "DEAD" in little-endian memory */
#define WDT_CTRL	0x030090b0
#define WDT_KEY		0x16aa14af
#define TICKS		0x00014c3c	/* the firmware's 10 ms tick counter */
#define POLL		0x0000fb10	/* the call this replaces */
#define IRQ_OFF		0x0000f96c
#define CRASHDUMP	0x00011288	/* never returns */
/* a jump target in the firmware, seen from this code (linked at 0x3000): a bare number would
 * be taken as an offset */
#define FW(addr)	_start + (addr) - 0x3000

/* load a 32-bit constant; hi()/lo() are OpenRISC relocation operators */
#define LI(reg, value)	l.movhi reg, hi(value) ; l.ori reg, reg, lo(value)

	.section .text
	.global _start
_start:
	/* r9 holds the return into the poll loop, so end with a jump to the replaced function */
	LI(r3, WDT_CTRL)
	LI(r4, WDT_KEY)
	l.sw	0(r3), r4

	LI(r5, TICKS)
	l.lwz	r7, 0(r5)		/* now */
	LI(r6, deadline)

	LI(r3, MAILBOX)
	l.lwz	r4, 0(r3)
	LI(r5, DEAD)
	l.sfne	r4, r5
	l.bf	1f
	 l.nop
	l.sw	0(r3), r0		/* taken: start.S waits for this */
	l.lwz	r4, 4(r3)		/* seconds from now */
	l.addi	r5, r0, 100
	l.mul	r4, r4, r5
	l.add	r4, r4, r7
	l.ori	r4, r4, 1		/* 0 means off */
	l.sw	0(r6), r4
1:	l.lwz	r4, 0(r6)
	l.sfeqi	r4, 0
	l.bf	2f
	 l.nop
	l.sub	r4, r7, r4		/* signed, so the counter may wrap */
	l.sflts	r4, r0
	l.bf	2f
	 l.nop
	/* expired: interrupts off, as in the firmware's message handler, then its crash dump */
	l.jal	FW(IRQ_OFF)
	 l.nop
	l.j	FW(CRASHDUMP)
	 l.addi	r2, r0, 0		/* as that handler calls it */
2:	l.j	FW(POLL)
	 l.nop

deadline:
	.word	0
