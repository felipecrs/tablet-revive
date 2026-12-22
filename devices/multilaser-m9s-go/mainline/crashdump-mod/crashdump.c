// SPDX-License-Identifier: GPL-2.0
/*
 * Test module for the stock Android kernel (4.9.56) of the Multilaser M9S-Go: asks the secure
 * monitor for crash dump mode, the call the vendor kernel makes from panic() when built with
 * CONFIG_SUNXI_DUMP (kernel/panic.c, arisc_set_crashdump_mode(), message ARISC_CRASHDUMP).
 * The arisc then puts the DRAM in self-refresh and resets the system; boot0 brings the DRAM back
 * and jumps to FEL, so a PC can read the RAM over USB.
 *
 * It imports no symbols (the smc is inline), so it loads without matching symbol versions.
 * Function id: ARM_SMCCC_CALL_VAL(FAST, SMC32, OEM, 0) + ARISC_MESSAGE_BASE 0x10 + 0x85.
 */
#include <linux/init.h>
#include <linux/module.h>

MODULE_LICENSE("GPL");
MODULE_DESCRIPTION("Enter the Allwinner crash dump mode (reset into FEL with the RAM kept)");

static int __init crashdump_init(void)
{
	register unsigned long r0 asm("r0") = 0x83000095UL;
	register unsigned long r1 asm("r1") = 0;
	register unsigned long r2 asm("r2") = 0;
	register unsigned long r3 asm("r3") = 0;

	asm volatile(".inst 0xe1600070\t@ smc #0 (ARM encoding; the build's base arch has no sec extension)"
		     : "+r"(r0), "+r"(r1), "+r"(r2), "+r"(r3) : : "memory");
	for (;;)
		cpu_relax();
	return 0;
}

module_init(crashdump_init);
