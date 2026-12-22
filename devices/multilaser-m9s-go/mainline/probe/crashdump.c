/*
 * Asks the secure monitor for "crash dump mode", the call the vendor kernel makes on a panic
 * when built with CONFIG_SUNXI_DUMP (kernel/panic.c, arisc_set_crashdump_mode()). The arisc then
 * puts the RAM in self-refresh and resets the system; the RAM keeps its contents through that
 * reset, so a log left in the ramoops region is still there when Android boots again.
 *
 * Before the call it writes a message into the ramoops console zone, which Android shows as
 * /sys/fs/pstore/console-ramoops-0 if the RAM survived, and it arms the watchdog (16 s) so that if
 * the call does nothing the tablet still returns to Android.
 * Function id: ARM_SMCCC_CALL_VAL(FAST, SMC32, OEM, 0) + ARISC_MESSAGE_BASE 0x10 + 0x85.
 */
typedef unsigned int u32;

#define WDT_BASE 0x030090a0u

/* the stock ramoops layout (0x48106000, 0x60000): one dmesg zone, then the console zone */
#define RAMOOPS_CONSOLE 0x48126000u

static void ramoops_console_put(const char *msg)
{
	volatile u32 *z = (volatile u32 *)RAMOOPS_CONSOLE;
	volatile char *d = (volatile char *)(RAMOOPS_CONSOLE + 12);
	u32 n = 0;

	while (msg[n]) {
		d[n] = msg[n];
		n++;
	}
	z[1] = 0;		/* start */
	z[2] = n;		/* size */
	z[0] = 0x43474244;	/* "DBGC": the buffer is valid */
}

void probe_main(u32 r0, u32 r1, u32 r2, u32 cpsr)
{
	(void)r0; (void)r1; (void)r2; (void)cpsr;
	volatile u32 *w = (volatile u32 *)WDT_BASE;
	const u32 key = 0x16aa0000;

	w[0x14 / 4] = (w[0x14 / 4] & ~3u) | 1u | key;
	w[0x18 / 4] = (0xbu << 4) | 1u | key;

	ramoops_console_put("PROBE: written to the ramoops console zone just before smc 0x83000095\n");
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
