// First-boot test init for the mainline A50 kernel. Static, no libraries beyond libc.
//
// It shows on the screen (and copies to the kernel log, so ramoops keeps it) what the
// kernel found, in pages that repeat, then reboots by itself after BOOT_SECONDS so a
// test image never leaves the tablet stuck.
//
//   arm-linux-gnueabihf-gcc -O2 -static -o init init.c
#define _GNU_SOURCE
#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/klog.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/stat.h>
#include <sys/utsname.h>
#include <time.h>
#include <unistd.h>

#define BOOT_SECONDS 600
#define PAGE_SECONDS 7

static int kmsg = -1;

static void say(const char *fmt, ...)
{
	char line[512];
	va_list ap;

	va_start(ap, fmt);
	vsnprintf(line, sizeof(line), fmt, ap);
	va_end(ap);
	printf("%s\n", line);
	fflush(stdout);
	if (kmsg >= 0) {
		char k[560];
		int n = snprintf(k, sizeof(k), "<5>a50-init: %s\n", line);
		if (write(kmsg, k, n) < 0)
			kmsg = -1;
	}
}

// Print the first `max` lines of a file, each cut to 126 columns; `grep` (if set) keeps matching lines only.
static void show_file(const char *path, int max, const char *grep)
{
	FILE *f = fopen(path, "r");
	char buf[512];
	int n = 0;

	if (!f) {
		say("%s: %s", path, strerror(errno));
		return;
	}
	while (n < max && fgets(buf, sizeof(buf), f)) {
		buf[strcspn(buf, "\n")] = 0;
		if (grep && !strstr(buf, grep))
			continue;
		buf[126] = 0;
		say("%s", buf);
		n++;
	}
	fclose(f);
}

static void list_dir(const char *path)
{
	char out[400] = "";
	struct dirent *e;
	DIR *d = opendir(path);

	if (!d) {
		say("%s: none", path);
		return;
	}
	while ((e = readdir(d))) {
		if (e->d_name[0] == '.')
			continue;
		if (strlen(out) + strlen(e->d_name) + 2 < sizeof(out)) {
			strcat(out, e->d_name);
			strcat(out, " ");
		}
	}
	closedir(d);
	say("%s: %s", path, out[0] ? out : "(empty)");
}

// Warnings and errors from the kernel log, newest last.
static void show_log_problems(int max)
{
	static char log[1 << 20];
	int len = klogctl(3, log, sizeof(log) - 1); // SYSLOG_ACTION_READ_ALL
	char *lines[4096];
	int n = 0, shown = 0;

	if (len <= 0)
		return;
	log[len] = 0;
	for (char *p = strtok(log, "\n"); p && n < 4096; p = strtok(NULL, "\n")) {
		char low[200];
		size_t i;

		for (i = 0; i < sizeof(low) - 1 && p[i]; i++)
			low[i] = tolower((unsigned char)p[i]);
		low[i] = 0;
		if (strstr(low, "fail") || strstr(low, "error") || strstr(low, "warn") ||
		    strstr(low, "unable") || strstr(low, "can't") || strstr(low, "invalid") ||
		    strstr(low, "bug") || strstr(low, "oops"))
			lines[n++] = p;
	}
	say("kernel log: %d lines mention a problem; last %d:", n, max);
	for (int i = n > max ? n - max : 0; i < n; i++, shown++) {
		lines[i][126] = 0;
		say("%s", lines[i]);
	}
}

static void page_system(void)
{
	struct utsname u;

	uname(&u);
	say("=== A50 mainline test: %s %s ===", u.release, u.machine);
	show_file("/proc/cmdline", 2, NULL);
	show_file("/proc/meminfo", 2, NULL);
	say("cpus online: %ld", sysconf(_SC_NPROCESSORS_ONLN));
	show_file("/proc/cpuinfo", 40, "model name");
	show_file("/proc/version", 1, NULL);
	show_file("/sys/firmware/devicetree/base/model", 1, NULL);
	show_log_problems(18);
}

static void page_devices(void)
{
	say("=== devices ===");
	list_dir("/sys/class/mmc_host");
	list_dir("/sys/bus/mmc/devices");
	list_dir("/sys/bus/sdio/devices");
	list_dir("/sys/class/block");
	list_dir("/sys/class/net");
	list_dir("/sys/class/input");
	list_dir("/sys/class/power_supply");
	list_dir("/sys/class/thermal");
	list_dir("/sys/class/drm");
	list_dir("/sys/class/graphics");
	list_dir("/sys/class/udc");
	list_dir("/sys/class/pstore");
	list_dir("/sys/fs/pstore");
	list_dir("/sys/bus/platform/drivers");
}

static void page_clocks(void)
{
	// The CCU driver computes these from what the bootloader left in the registers;
	// compare with the vendor kernel's clk_summary saved from the stock firmware.
	static const char *const names[] = { "dcxo24M", "pll-cpux", "pll-ddr0", "pll-periph0",
		"pll-periph1", "pll-video0", "pll-video1", "pll-ve", "pll-de", "pll-gpu",
		"cpux", "axi", "psi-ahb1-ahb2", "ahb3", "apb1", "apb2", "mbus", "mmc0", "mmc1",
		"bus-uart0", "tcon-lcd0", "de0", "gpu" };

	say("=== clock tree as the mainline driver reads it (kHz) ===");
	FILE *f = fopen("/sys/kernel/debug/clk/clk_summary", "r");
	char buf[512];

	if (!f) {
		say("no clk_summary (debugfs or clock driver missing)");
		return;
	}
	while (fgets(buf, sizeof(buf), f)) {
		for (size_t i = 0; i < sizeof(names) / sizeof(*names); i++) {
			char *p = buf;

			while (*p == ' ')
				p++;
			if (!strncmp(p, names[i], strlen(names[i])) && p[strlen(names[i])] == ' ') {
				buf[strcspn(buf, "\n")] = 0;
				buf[126] = 0;
				say("%s", buf);
				break;
			}
		}
	}
	fclose(f);
}

static void page_irq(void)
{
	say("=== interrupts and memory map ===");
	show_file("/proc/interrupts", 30, NULL);
}

int main(void)
{
	void (*pages[])(void) = { page_system, page_devices, page_clocks, page_irq };
	time_t start = time(NULL);

	mount("devtmpfs", "/dev", "devtmpfs", 0, NULL);
	mount("proc", "/proc", "proc", 0, NULL);
	mount("sysfs", "/sys", "sysfs", 0, NULL);
	mount("debugfs", "/sys/kernel/debug", "debugfs", 0, NULL);
	mount("pstore", "/sys/fs/pstore", "pstore", 0, NULL);
	kmsg = open("/dev/kmsg", O_WRONLY);
	klogctl(8, NULL, 4); // console loglevel: keep later kernel messages off the pages

	for (;;) {
		for (size_t i = 0; i < sizeof(pages) / sizeof(*pages); i++) {
			say("\n\n");
			pages[i]();
			say("--- page %zu of %zu, reboot in %ld s ---", i + 1,
			    sizeof(pages) / sizeof(*pages), BOOT_SECONDS - (long)(time(NULL) - start));
			sleep(PAGE_SECONDS);
			if (time(NULL) - start >= BOOT_SECONDS) {
				say("rebooting");
				sync();
				reboot(RB_AUTOBOOT);
				for (;;)
					sleep(1);
			}
		}
	}
}
