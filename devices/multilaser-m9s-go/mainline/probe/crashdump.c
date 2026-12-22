/*
 * Asks the secure monitor for "crash dump mode", the call the vendor kernel makes on a panic
 * when built with CONFIG_SUNXI_DUMP (kernel/panic.c, arisc_set_crashdump_mode()). The expected
 * result is a reset into boot0, which brings the RAM up without clearing it and jumps to FEL, so
 * a PC can read the RAM (and load code into it) over USB.
 *
 * Before the call it writes marker words into RAM so the PC can tell whether RAM survived, and it
 * arms the watchdog (16 s) so that if the call does nothing the tablet still returns to Android.
 * Function id: ARM_SMCCC_CALL_VAL(FAST, SMC32, OEM, 0) + ARISC_MESSAGE_BASE 0x10 + 0x85.
 */
typedef unsigned int u32;

#define WDT_BASE 0x030090a0u

static const u32 marker_addr[] = { 0x42800000u, 0x50000000u, 0x60000000u, 0x7e000000u };

void probe_main(u32 r0, u32 r1, u32 r2, u32 cpsr)
{
	(void)r0; (void)r1; (void)r2; (void)cpsr;
	volatile u32 *w = (volatile u32 *)WDT_BASE;
	const u32 key = 0x16aa0000;

	w[0x14 / 4] = (w[0x14 / 4] & ~3u) | 1u | key;
	w[0x18 / 4] = (0xbu << 4) | 1u | key;

	for (u32 i = 0; i < 4; i++) {
		volatile u32 *p = (volatile u32 *)marker_addr[i];

		p[0] = 0xc0ffee00 + i;
		p[1] = 0x600df00d;
		p[2] = marker_addr[i];
		p[3] = 0xfeedface;
	}
	/* push the markers out of the data cache in case the bootloader left it on */
	for (u32 i = 0; i < 4; i++)
		asm volatile("mcr p15, 0, %0, c7, c10, 1" : : "r"(marker_addr[i]) : "memory");
	asm volatile("dsb" : : : "memory");

	register u32 id asm("r0") = 0x83000095u;
	register u32 a1 asm("r1") = 0;
	register u32 a2 asm("r2") = 0;
	register u32 a3 asm("r3") = 0;

	asm volatile(".arch_extension sec\n\tsmc #0" : "+r"(id) : "r"(a1), "r"(a2), "r"(a3) : "memory");
	/* still here: the call returned (r0 holds its result); let the watchdog take over */
	for (;;)
		asm volatile("wfi");
}
