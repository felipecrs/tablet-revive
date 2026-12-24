// First-boot test init for the mainline A50 kernel. Static, no libraries beyond libc.
//
// It shows one still screen (kernel, CPUs, memory, where the shell is, when it reboots), writes
// what the kernel found to the ramoops pmsg zone so Android can read it, and reboots by itself
// after BOOT_SECONDS so a test image never leaves the tablet stuck.
//
//   arm-linux-gnueabihf-gcc -O2 -static -o init init.c
#define _GNU_SOURCE
#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <signal.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/klog.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/stat.h>
#include <sys/utsname.h>
#include <sys/wait.h>
#include <unistd.h>

#ifndef BOOT_SECONDS
#define BOOT_SECONDS 40
#endif
// after this long the slow devices are in, and the details are logged
#define LOG_SECONDS (BOOT_SECONDS < 30 ? BOOT_SECONDS : 30)
// CARD_ROOT=1 hands over to the SD card when it has a root made by rootfs/build.sh
#ifndef CARD_ROOT
#define CARD_ROOT 0
#endif
// NAND_ROOT=1 hands over to the root on internal storage, see "Internal storage" in ../README.md
#ifndef NAND_ROOT
#define NAND_ROOT 0
#endif

static int pmsg = -1;
static int on_screen = 1; // else say() writes to the pmsg log only

static void say(const char *fmt, ...)
{
	char line[512];
	va_list ap;

	va_start(ap, fmt);
	vsnprintf(line, sizeof(line), fmt, ap);
	va_end(ap);
	if (on_screen) {
		printf("%s\n", line);
		fflush(stdout);
	}
	// /dev/pmsg0 is the ramoops pmsg zone: it survives the reset and shows up in Android as
	// /sys/fs/pstore/pmsg-ramoops-0, without going through the console (which the screen uses).
	if (pmsg >= 0 && write(pmsg, line, strlen(line)) >= 0)
		write(pmsg, "\n", 1);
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

// What a person looking at the tablet needs; the rest goes to the log.
static void show_screen(void)
{
	struct utsname u;

	uname(&u);
	say("=== A50 mainline test: %s %s ===", u.release, u.machine);
	say("cpus online: %ld", sysconf(_SC_NPROCESSORS_ONLN));
	show_file("/proc/meminfo", 1, NULL);
	say("shell: 172.16.42.1 port 2323, over the USB cable");
	if (BOOT_SECONDS < 3600)
		say("reboots to Android in %d s", BOOT_SECONDS);
	else // tablet-revive leaves the reset to the 45 minute deadline
		say("back to Android: run reboot -f, or wait (45 min after tablet-revive boot or dev)");
}

// Write a string to a file (configfs attributes take one value each).
static int put(const char *path, const char *value)
{
	int fd = open(path, O_WRONLY);
	ssize_t n;

	if (fd < 0)
		return -1;
	n = write(fd, value, strlen(value));
	close(fd);
	return n < 0 ? -1 : 0;
}

// Symlink one configfs directory into another (how a function joins a configuration).
static void link_into(const char *from, const char *to)
{
	if (symlink(from, to) && errno != EEXIST)
		say("gadget: link %s: %s", to, strerror(errno));
}

// A USB gadget on the first device controller with two functions. CDC ACM: the PC sees a COM port
// (inbox usbser on Windows) and /dev/ttyGS0 is the tablet's end. CDC NCM: a USB network adapter
// (inbox UsbNcm on Windows 11; the WINNCM compatible id also covers Windows 10), usb0 here.
static void gadget_up(void)
{
	static const char g[] = "/sys/kernel/config/usb_gadget/g1";
	char path[160], udc[256] = "";
	DIR *d;

	mount("configfs", "/sys/kernel/config", "configfs", 0, NULL);
	if (mkdir(g, 0755) && errno != EEXIST) {
		say("gadget: mkdir %s: %s", g, strerror(errno));
		return;
	}
	snprintf(path, sizeof(path), "%s/strings/0x409", g);
	mkdir(path, 0755);
	{
		static const struct { const char *name, *value; } attrs[] = {
			{ "idVendor", "0x1d6b" }, { "idProduct", "0x0104" },
			// a composite device with interface associations; bcdDevice tells Windows
			// this is not the serial-only gadget it has cached under the same ids
			{ "bDeviceClass", "0xef" }, { "bDeviceSubClass", "0x02" },
			{ "bDeviceProtocol", "0x01" }, { "bcdDevice", "0x0200" },
			{ "strings/0x409/manufacturer", "A50 mainline" },
			{ "strings/0x409/product", "M9S-Go test kernel" },
			{ "strings/0x409/serialnumber", "a50-1" },
		};
		for (size_t i = 0; i < sizeof(attrs) / sizeof(*attrs); i++) {
			snprintf(path, sizeof(path), "%s/%s", g, attrs[i].name);
			if (put(path, attrs[i].value))
				say("gadget: %s: %s", path, strerror(errno));
		}
	}
	snprintf(path, sizeof(path), "%s/functions/acm.usb0", g);
	if (mkdir(path, 0755) && errno != EEXIST)
		say("gadget: acm function: %s", strerror(errno));
	snprintf(path, sizeof(path), "%s/functions/ncm.usb0", g);
	if (mkdir(path, 0755) && errno != EEXIST)
		say("gadget: ncm function: %s", strerror(errno));
	{
		// made-up, locally administered addresses: fixed, so the PC keeps one adapter
		static const struct { const char *name, *value; } attrs[] = {
			{ "functions/ncm.usb0/dev_addr", "02:a5:00:00:00:01" },
			{ "functions/ncm.usb0/host_addr", "02:a5:00:00:00:02" },
			{ "functions/ncm.usb0/os_desc/interface.ncm/compatible_id", "WINNCM" },
			{ "os_desc/use", "1" }, { "os_desc/b_vendor_code", "0xcd" },
			{ "os_desc/qw_sign", "MSFT100" },
		};
		for (size_t i = 0; i < sizeof(attrs) / sizeof(*attrs); i++) {
			snprintf(path, sizeof(path), "%s/%s", g, attrs[i].name);
			if (put(path, attrs[i].value))
				say("gadget: %s: %s", path, strerror(errno));
		}
	}
	snprintf(path, sizeof(path), "%s/configs/c.1", g);
	mkdir(path, 0755);
	snprintf(path, sizeof(path), "%s/configs/c.1/strings/0x409", g);
	mkdir(path, 0755);
	snprintf(path, sizeof(path), "%s/configs/c.1/strings/0x409/configuration", g);
	put(path, "serial");
	{
		char to[160];

		snprintf(path, sizeof(path), "%s/functions/acm.usb0", g);
		snprintf(to, sizeof(to), "%s/configs/c.1/acm.usb0", g);
		link_into(path, to);
		snprintf(path, sizeof(path), "%s/functions/ncm.usb0", g);
		snprintf(to, sizeof(to), "%s/configs/c.1/ncm.usb0", g);
		link_into(path, to);
		snprintf(path, sizeof(path), "%s/configs/c.1", g);
		snprintf(to, sizeof(to), "%s/os_desc/c.1", g);
		link_into(path, to);
	}
	d = opendir("/sys/class/udc");
	while (d) {
		struct dirent *e = readdir(d);

		if (!e)
			break;
		if (e->d_name[0] != '.') {
			snprintf(udc, sizeof(udc), "%s", e->d_name);
			break;
		}
	}
	if (d)
		closedir(d);
	snprintf(path, sizeof(path), "%s/UDC", g);
	if (!udc[0] || put(path, udc))
		say("gadget: no UDC bound (%s)", udc[0] ? strerror(errno) : "none found");
	else
		say("gadget: bound to %s, serial port is /dev/ttyGS0", udc);
}

// Run a command again whenever it ends.
static void supervise(char *const argv[])
{
	if (fork())
		return;
	for (;;) {
		pid_t pid = fork();

		if (pid == 0) {
			int null = open("/dev/null", O_WRONLY); // keep the screen still

			dup2(null, 1);
			dup2(null, 2);
			execv("/bin/busybox", argv);
			_exit(1);
		}
		if (pid > 0)
			waitpid(pid, NULL, 0);
		sleep(1);
	}
}

// The network side: 172.16.42.1 (the postmarketOS convention), a DHCP server that hands the PC
// 172.16.42.2 with no router or DNS, and a root shell per TCP connection on port 2323. Only the
// cable reaches it; the serial port is an equally open root shell.
static void network_up(void)
{
	static char *const ifup[] = { "ifconfig", "usb0", "172.16.42.1", "netmask",
		"255.255.255.0", "up", NULL };
	static char *const dhcp[] = { "udhcpd", "-f", "/etc/udhcpd.conf", NULL };
	static char *const shell[] = { "tcpsvd", "-E", "172.16.42.1", "2323", "/bin/sh", "-c",
		"exec /bin/sh 2>&1", NULL };
	pid_t pid = fork();

	if (pid == 0) {
		execv("/bin/busybox", ifup);
		_exit(1);
	}
	waitpid(pid, NULL, 0);
	supervise(dhcp);
	supervise(shell);
}

// Keep a shell on the gadget's serial port: the tty hangs up when the PC closes the port, so
// start a new one each time.
static void shell_on_gadget(void)
{
	if (fork())
		return;
	for (;;) {
		pid_t pid = fork();

		if (pid == 0) {
			int fd;

			setsid();
			fd = open("/dev/ttyGS0", O_RDWR);
			if (fd < 0)
				_exit(1);
			ioctl(fd, TIOCSCTTY, 0);
			dup2(fd, 0);
			dup2(fd, 1);
			dup2(fd, 2);
			execl("/bin/busybox", "sh", (char *)NULL);
			_exit(1);
		}
		if (pid > 0)
			waitpid(pid, NULL, 0);
		sleep(1);
	}
}

// Hand over to the root filesystem mounted on /newroot. Returns only if that fails.
static void switch_to_newroot(void)
{
	mount("/dev", "/newroot/dev", NULL, MS_MOVE, NULL);
	mount("/proc", "/newroot/proc", NULL, MS_MOVE, NULL);
	mount("/sys", "/newroot/sys", NULL, MS_MOVE, NULL);
	execl("/bin/busybox", "switch_root", "/newroot", "/sbin/init", (char *)NULL);
	say("switch_root: %s", strerror(errno));
}

// Sleep, and hand over once the PC has loaded a system into RAM (`tablet-revive boot --ram`): it
// mounts it on /newroot and then makes /switch.
static void nap(int seconds)
{
	struct stat st;

	while (seconds-- > 0) {
		if (!stat("/switch", &st)) {
			unlink("/switch");
			say("switching to the root in RAM");
			kill(-1, SIGKILL); // the shells and the DHCP server: the system starts its own
			while (wait(NULL) > 0)
				;
			// a usb0 left configured keeps the new system from setting it up
			if (!fork()) {
				execl("/bin/busybox", "sh", "-c",
					"ip addr flush dev usb0; ifconfig usb0 down", (char *)NULL);
				_exit(1);
			}
			wait(NULL);
			switch_to_newroot();
		}
		sleep(1);
	}
}

// The root on internal storage: a squashfs image, a file on Android's cache partition, with a
// writable layer in RAM. Android's file system stays as it is. Returns if there is none.
static void nand_root(void)
{
	const char *layers = "lowerdir=/rom,upperdir=/rw/upper,workdir=/rw/work";
	int status = -1;
	pid_t pid;

	mkdir("/cache", 0755);
	mkdir("/rom", 0755);
	mkdir("/rw", 0755);
	mkdir("/newroot", 0755);
	// noload: a journal cannot be replayed on a read-only disk
	if (mount("/dev/nand0p9", "/cache", "ext4", MS_RDONLY, "noload")) {
		say("no cache partition: %s", strerror(errno));
		return;
	}
	pid = fork();
	if (!pid) { // busybox sets up the loop device
		execl("/bin/busybox", "mount", "-t", "squashfs", "-o", "ro,loop",
		      "/cache/root.squashfs", "/rom", (char *)NULL);
		_exit(1);
	}
	if (pid > 0)
		waitpid(pid, &status, 0);
	if (status || mount("tmpfs", "/rw", "tmpfs", 0, "size=50%") || mkdir("/rw/upper", 0755) ||
	    mkdir("/rw/work", 0755) || mount("overlay", "/newroot", "overlay", 0, layers)) {
		say("no root on the cache partition");
		return;
	}
	say("switching to the root on internal storage");
	switch_to_newroot();
}

// Hand over to the root filesystem on the SD card, if it has one. Returns if there is none.
static void card_root(void)
{
	struct stat st;

	for (int i = 0; i < 30 && stat("/dev/mmcblk0p1", &st); i++)
		usleep(100000); // the card is found a second or two into the boot
	// after a kexec the first probe of the card sometimes fails (-110) and a second works
	if (stat("/dev/mmcblk0p1", &st)) {
		put("/sys/bus/platform/drivers/sunxi-mmc/unbind", "4020000.mmc");
		put("/sys/bus/platform/drivers/sunxi-mmc/bind", "4020000.mmc");
		for (int i = 0; i < 30 && stat("/dev/mmcblk0p1", &st); i++)
			usleep(100000);
	}
	mkdir("/newroot", 0755);
	if (mount("/dev/mmcblk0p1", "/newroot", "ext4", 0, NULL))
		return;
	if (stat("/newroot/etc/a50-root", &st)) {
		umount("/newroot");
		return;
	}
	say("switching to the root on the SD card");
	switch_to_newroot();
}

int main(void)
{
	mount("devtmpfs", "/dev", "devtmpfs", 0, NULL);
	mount("proc", "/proc", "proc", 0, NULL);
	mount("sysfs", "/sys", "sysfs", 0, NULL);
	mount("debugfs", "/sys/kernel/debug", "debugfs", 0, NULL);
	mount("pstore", "/sys/fs/pstore", "pstore", 0, NULL);
	pmsg = open("/dev/pmsg0", O_WRONLY);
	klogctl(8, NULL, 4); // console loglevel: keep later kernel messages off the screen
	printf("\033[2J\033[H"); // clear the boot messages
	setenv("PATH", "/bin:/sbin", 1);
	if (!fork()) {
		execl("/bin/busybox", "busybox", "--install", "-s", "/bin", (char *)NULL);
		_exit(1);
	}
	wait(NULL);
	gadget_up();
	if (CARD_ROOT)
		card_root();
	if (NAND_ROOT)
		nand_root();
	shell_on_gadget();
	network_up();

	show_screen();
	nap(LOG_SECONDS);
	on_screen = 0;
	page_system();
	page_devices();
	page_clocks();
	page_irq();
	on_screen = 1;
	nap(BOOT_SECONDS - LOG_SECONDS);
	say("rebooting");
	sync();
	reboot(RB_AUTOBOOT);
	for (;;)
		sleep(1);
}
