/*
 * Bare-metal probe for the M9S-Go: replaces the kernel in a boot or recovery image, reports what
 * the bootloader hands over, then resets the tablet through the watchdog so Android comes back
 * by itself. No libc, no interrupts, no MMU setup.
 *
 * Two ways to read the result:
 *  - On the screen: red, green and blue bands at the top (any other order means the framebuffer
 *    is not a8r8g8b8), then 8 lines of hex, two values per line, same order as `values[]`.
 *  - After the reset, from Android: `su 0 cat /sys/fs/pstore/console-ramoops-0`. The text is written into the
 *    ramoops region (0x48106000, 3 x 0x20000) as persistent_ram buffers, so the stock kernel
 *    shows it as the previous boot's log. Needs DRAM to survive the watchdog reset.
 * An empty pstore after this runs means one of: the bootloader never ran the image, the probe
 * died, or DRAM was cleared by the reset.
 */
typedef unsigned int u32;
typedef unsigned char u8;

#define FB_BASE   0x46400000u
#define FB_STRIDE 4096u
#define FB_W      1024u
#define FB_H      600u
#define PAGES     2u /* the bootloader's framebuffer is two screens tall */

#define RAMOOPS_BASE 0x48106000u
#define RAMOOPS_ZONE 0x20000u
#define WDT_BASE     0x030090a0u /* sun6i layout: ctrl +0x10, cfg +0x14, mode +0x18 */
#define CCU_BASE     0x03001000u
#define DE_MIXER     0x01100000u /* display engine, mixer 0 */

static volatile u32 *const fb = (volatile u32 *)FB_BASE;

/* 3x5 glyphs for 0-9 A-F, one row per 3 bits, top row in the highest bits */
static const unsigned short font[16] = {
	0x7b6f, 0x2c97, 0x73e7, 0x73cf, 0x5bc9, 0x79cf, 0x79ef, 0x7249,
	0x7bef, 0x7bcf, 0x7bed, 0x6bae, 0x7927, 0x6b6e, 0x79e7, 0x79e4,
};

static u32 page; /* which of the two stacked screens rect() draws into */

static void rect(u32 x, u32 y, u32 w, u32 h, u32 colour)
{
	for (u32 j = 0; j < h; j++)
		for (u32 i = 0; i < w; i++)
			fb[(page * FB_H + y + j) * (FB_STRIDE / 4) + x + i] = colour;
}

#define INK 0x00000000u /* black if the pixel word is plain ARGB; the chart shows what it really is */

static void glyph(u32 x, u32 y, u32 digit, u32 s)
{
	for (u32 row = 0; row < 5; row++)
		for (u32 col = 0; col < 3; col++)
			if (font[digit] >> (14 - (row * 3 + col)) & 1)
				rect(x + col * s, y + row * s, s, s, INK);
}

static void hex(u32 x, u32 y, u32 v, u32 s)
{
	for (u32 n = 0; n < 8; n++)
		glyph(x + n * 4 * s, y, v >> (28 - 4 * n) & 0xf, s);
}

static void clean(u32 start, u32 len)
{
	/* push written data out in case the bootloader left its data cache on */
	for (u32 a = start & ~63u; a < start + len; a += 64)
		asm volatile("mcr p15, 0, %0, c7, c10, 1" : : "r"(a) : "memory");
	asm volatile("dsb" : : : "memory");
}

static u32 read_word(u32 addr)
{
	return addr >= 0x40000000u && addr < 0x80000000u ? *(volatile u32 *)addr : 0xbadadd12;
}

static void wdt_kick(void)
{
	((volatile u32 *)WDT_BASE)[0x10 / 4] = 1u | (0xa57u << 1) | 0x16aa0000u;
}

/* keep the screen up for about `seconds`, feeding the watchdog; reset follows within 16 s */
static void hold(u32 seconds, u32 freq)
{
	u32 lo, hi, start;

	asm volatile("mrrc p15, 0, %0, %1, c14" : "=r"(start), "=r"(hi));
	for (;;) {
		wdt_kick();
		asm volatile("mrrc p15, 0, %0, %1, c14" : "=r"(lo), "=r"(hi));
		if (lo - start > seconds * (freq ? freq : 24000000u))
			return;
	}
}

static void wdt_arm(void)
{
	volatile u32 *w = (volatile u32 *)WDT_BASE;
	const u32 key = 0x16aa0000; /* newer parts need it, older ones ignore the upper bits */

	w[0x14 / 4] = (w[0x14 / 4] & ~3u) | 1u | key; /* reset the whole system */
	w[0x18 / 4] = (0xbu << 4) | 1u | key;         /* 16 s, enabled */
}

/* the text that goes to pstore */
static char text[1536];
static u32 text_len;

static void put(const char *s)
{
	while (*s && text_len < sizeof(text))
		text[text_len++] = *s++;
}

static void put_hex(u32 v, int digits)
{
	for (int n = 4 * (digits - 1); n >= 0; n -= 4)
		if (text_len < sizeof(text))
			text[text_len++] = "0123456789abcdef"[v >> n & 0xf];
}

static void put_kv(const char *name, u32 v)
{
	put(name);
	put("=");
	put_hex(v, 8);
	put("\n");
}

static void to_pstore(void)
{
	for (u32 z = 0; z < 3; z++) {
		volatile u32 *buf = (volatile u32 *)(RAMOOPS_BASE + z * RAMOOPS_ZONE);
		volatile u8 *data = (volatile u8 *)(buf + 3);

		buf[0] = 0x43474244; /* persistent_ram signature "DBGC" */
		buf[1] = 0;          /* start */
		buf[2] = text_len;   /* size */
		for (u32 i = 0; i < text_len; i++)
			data[i] = text[i];
		clean((u32)buf, 12 + text_len);
	}
}

/* One screen: byte-pattern swatches on top, optional display-engine dump below, page number
 * bottom right. Drawn on both pages so we also learn which one is scanned out. */
static void paint_page(u32 p, const u32 *values, const u32 *de)
{
	static const u32 swatch[8] = {
		0x00000000, 0x000000ff, 0x0000ff00, 0x00ff0000,
		0xff000000, 0x00ffffff, 0xff0000ff, 0xffffffff,
	};

	page = p;
	rect(0, 0, FB_W, FB_H, 0xffffffff);
	for (u32 i = 0; i < 8; i++)
		rect(i * 128, 0, 128, 60, swatch[i]);
	if (!de) {
		for (u32 line = 0; line < 8; line++) {
			hex(20, 80 + line * 60, values[line * 2], 6);
			hex(300, 80 + line * 60, values[line * 2 + 1], 6);
		}
	} else {
		for (u32 i = 0; i < 24; i++)
			hex(10 + (i % 6) * 170, 80 + (i / 6) * 40, de[i], 4);
	}
	glyph(900, 400, p, 30); /* big 0 or 1: the page this is */
}

static void paint(const u32 *values, const u32 *de)
{
	paint_page(0, values, de);
	paint_page(1, values, de);
}

void probe_main(u32 r0, u32 r1, u32 r2, u32 cpsr)
{
	u32 midr, mpidr, sctlr, cntfrq, pfr1, mmfr0, sp, pc;

	wdt_arm();

	asm volatile("mrc p15, 0, %0, c0, c0, 0" : "=r"(midr));
	asm volatile("mrc p15, 0, %0, c0, c0, 5" : "=r"(mpidr));
	asm volatile("mrc p15, 0, %0, c1, c0, 0" : "=r"(sctlr));
	asm volatile("mrc p15, 0, %0, c14, c0, 0" : "=r"(cntfrq));
	asm volatile("mrc p15, 0, %0, c0, c1, 1" : "=r"(pfr1));
	asm volatile("mrc p15, 0, %0, c0, c1, 4" : "=r"(mmfr0));
	asm volatile("mov %0, sp" : "=r"(sp));
	asm volatile("mov %0, pc" : "=r"(pc));

	const char *const names[16] = {
		"r0", "r1", "r2", "cpsr", "midr", "mpidr", "sctlr", "cntfrq",
		"r2word0", "r2word1", "pc", "sp", "id_pfr1", "id_mmfr0", "magic", "zero",
	};
	const u32 values[16] = {
		r0, r1, r2, cpsr, midr, mpidr, sctlr, cntfrq,
		read_word(r2), read_word(r2 + 4), pc, sp, pfr1, mmfr0, 0x600df00d, 0,
	};

	put("A50 PROBE\n");
	for (u32 i = 0; i < 14; i++)
		put_kv(names[i], values[i]);
	to_pstore(); /* first, in case anything below dies */

	paint(values, 0);
	clean(FB_BASE, FB_STRIDE * FB_H * PAGES);

	/* display engine: the layer the bootloader set up for the logo, to settle the pixel format */
	u32 de[24];
	static const u32 de_off[] = {
		0x0000, 0x0004, 0x0008, 0x000c, 0x1000,
		0x2000, 0x2004, 0x200c, 0x2010,
		0x3000, 0x3004, 0x300c, 0x3010,
		0x4000, 0x4004, 0x400c, 0x4010,
		0x5000, 0x5004, 0x500c, 0x5010,
	};
	/* a square along the bottom edge before each read: the last one drawn names the read that hung */
	for (u32 i = 0; i < 23; i++) {
		page = 0;
		rect(i * 44, 570, 36, 24, 0xff000000);
		page = 1;
		rect(i * 44, 570, 36, 24, 0xff000000);
		de[i] = i < 21 ? *(volatile u32 *)(DE_MIXER + de_off[i])
			       : *(volatile u32 *)(0x06511000u + (i - 21) * 0x40); /* TCON LCD0: global, control */
	}
	de[23] = 0x600df00d;
	for (u32 i = 0; i < 23; i++) {
		put("de");
		put_hex(i, 2);
		put("=");
		put_hex(de[i], 8);
		put("\n");
	}
	paint(values, de);
	clean(FB_BASE, FB_STRIDE * FB_H * PAGES);

	/* clock unit registers the kernel's clock driver assumes; these touch device memory, so last */
	static const u32 ccu[] = { 0x000, 0x500, 0x510, 0x520, 0x524, 0x540, 0x800, 0x90c };
	for (u32 i = 0; i < sizeof(ccu) / sizeof(ccu[0]); i++) {
		put("ccu");
		put_hex(ccu[i], 3);
		put("=");
		put_hex(*(volatile u32 *)(CCU_BASE + ccu[i]), 8);
		put("\n");
	}
	to_pstore();
	hold(60, cntfrq); /* time to photograph the screen */
}
