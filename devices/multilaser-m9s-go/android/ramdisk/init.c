// SPDX-License-Identifier: GPL-2.0
/*
 * The init of the ramdisk that boots a newer Android. It loads binder64.ko under the usual binder
 * names (binder.devices= on the command line renames the built-in driver), and then:
 *
 * - with m9s.boot_system on the command line, boots the Android installed in the system partition
 *   (the boot partition), or, from the recovery partition as a test, either:
 *
 * - runs binder-test on all three and reboots, with the results in m9s-result.txt on the cache
 *   partition (pstore does not survive a reboot here), or
 * - with m9s.boot_android on the command line, boots the Android in the data partition's
 *   local/tmp/boot-android/ (system.img, and data.img, which it makes), in place of the installed
 *   one. A child stays behind to collect result.txt, kmsg.txt and logcat.txt in out/ there, to run
 *   the ramdisk's probe.sh once Android has booted and, before it reboots, to save getprop.txt,
 *   ps.txt, meminfo.txt, blocks.txt and screen.png. Nothing else is written but misc, where the recovery command is cleared, data.img and frp.img, which stands in
 *   for the factory reset protection partition. The other NAND partitions are made read-only.
 */
#define _FILE_OFFSET_BITS 64 /* data.img is over 2 GiB, more than a 32-bit off_t */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <grp.h>
#include <linux/loop.h>
#include <linux/reboot.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/sysmacros.h>
#include <sys/wait.h>
#include <unistd.h>

#define DEADLINE_S 90
/* a first boot optimises the apps, which is slow on this tablet; m9s.deadline= changes it */
#define BOOT_DEADLINE_S 900
#define BOOT_DIR "/store/local/tmp/boot-android"
#define OUT_DIR BOOT_DIR "/out" /* what the test leaves behind */
#define DATA_BYTES (3LL << 30) /* sparse: only what Android writes takes room */
#define FRP_BYTES (512 << 10) /* the real partition's size */
#define AID_SYSTEM 1000
/* from <linux/fs.h>, which clashes with <sys/mount.h> */
#define BLKROSET _IO(0x12, 93)
/* init reads this before the image's own property files, which win */
#define RAMDISK_PROP "/newroot/second_stage_resources/system/etc/ramdisk/build.prop"

static void say(const char *what, const char *detail)
{
	dprintf(1, "m9s-init: %s %s\n", what, detail);
}

static const char *command_line(void)
{
	static char cmdline[4096];

	if (!cmdline[0]) {
		int fd = open("/proc/cmdline", O_RDONLY);

		if (read(fd, cmdline, sizeof(cmdline) - 1) < 0)
			cmdline[0] = 0;
		close(fd);
	}
	return cmdline;
}

/* the NAND partitions may show up a moment after init starts */
static int wait_for(const char *path)
{
	int i;

	for (i = 0; i < 100 && access(path, F_OK); i++)
		usleep(100000);
	return access(path, F_OK);
}

/* "partitions=name@device:name@device..." on the command line, set by U-Boot */
static int partition(const char *name, char *path, size_t size)
{
	const char *at;
	char key[32];

	if (!(at = strstr(command_line(), " partitions=")))
		return -1;
	snprintf(key, sizeof(key), "%s@", name);
	for (at += strlen(" partitions="); at; at = strchr(at, ':')) {
		if (*at == ':')
			at++;
		if (!strncmp(at, key, strlen(key))) {
			at += strlen(key);
			snprintf(path, size, "/dev/%.*s", (int)strcspn(at, ": \n"), at);
			return 0;
		}
	}
	return -1;
}

/* stdout and stderr, also the tests', go to the result file; the kernel log if that fails */
static void open_results(void)
{
	char path[64];
	int fd = -1;

	mkdir("/cache", 0755);
	if (!partition("cache", path, sizeof(path)) && !wait_for(path)) {
		if (!mount(path, "/cache", "ext4", 0, NULL))
			fd = open("/cache/m9s-result.txt", O_WRONLY | O_CREAT | O_TRUNC | O_SYNC, 0644);
	}
	if (fd < 0)
		fd = open("/dev/kmsg", O_WRONLY);
	dup2(fd, 1);
	dup2(fd, 2);
}

/* says what binder.devices= did to the built-in driver */
static void say_builtin_devices(void)
{
	char names[128] = "";
	int fd = open("/sys/module/binder/parameters/devices", O_RDONLY);

	if (read(fd, names, sizeof(names) - 1) > 0)
		names[strcspn(names, "\n")] = 0;
	close(fd);
	say("built-in binder devices:", names);
}

/* a failed run must not come back to recovery on the next boot */
static void clear_recovery_command(void)
{
	static const char zero[2048];
	char path[64], command[33] = "";
	int fd;

	if (partition("misc", path, sizeof(path)) || wait_for(path) || (fd = open(path, O_RDWR)) < 0 ||
	    read(fd, command, sizeof(command) - 1) < 0 || lseek(fd, 0, SEEK_SET) ||
	    write(fd, zero, sizeof(zero)) != sizeof(zero) || fsync(fd)) {
		say("could not clear the recovery command", "");
		return;
	}
	close(fd);
	/* shows whether "adb reboot recovery" goes through misc on this bootloader */
	say("cleared the recovery command, which was:", command);
}

static void run(const char *program, const char *arg)
{
	int status = 0;
	pid_t pid = fork();

	if (pid == 0) {
		execl(program, program, arg, (char *)NULL);
		_exit(127);
	}
	waitpid(pid, &status, 0);
	say(status ? "FAILED" : "ok", arg);
}

static int load_binder(void)
{
	int module = open("/binder64.ko", O_RDONLY), failed;

	failed = syscall(SYS_finit_module, module, "devices=binder,hwbinder,vndbinder", 0);
	if (failed)
		say("FAILED to load binder64.ko:", strerror(errno));
	close(module);
	return failed;
}

/* set for the installed Android, whose failed boot must not loop */
static int installed;

static void reboot_now(const char *why)
{
	say(why, ", rebooting");
	sync();
	sleep(2);
	if (installed) /* into fastboot, where the computer can reflash */
		syscall(SYS_reboot, LINUX_REBOOT_MAGIC1, LINUX_REBOOT_MAGIC2,
			LINUX_REBOOT_CMD_RESTART2, "bootloader");
	reboot(RB_AUTOBOOT);
}

/* stops the boot if a step before Android's init fails, and says which */
static void must(int failed, const char *what)
{
	if (!failed)
		return;
	say(what, strerror(errno));
	reboot_now("the boot test failed");
}

static void boot_deadline(int signal)
{
	(void)signal;
	clear_recovery_command();
	reboot_now("deadline");
}

static int create(const char *name, int flags)
{
	char path[128];

	snprintf(path, sizeof(path), OUT_DIR "/%s", name);
	return open(path, O_WRONLY | O_CREAT | O_CLOEXEC | flags, 0644);
}

static void copy_kernel_log(void)
{
	static char record[8192];
	int kmsg = open("/dev/kmsg", O_RDONLY | O_CLOEXEC);
	int log = create("kmsg.txt", O_TRUNC | O_SYNC);
	ssize_t n;

	for (;;) {
		n = read(kmsg, record, sizeof(record));
		if (n > 0 && write(log, record, n) != n)
			break;
		/* EPIPE: records were overwritten before they were read */
		if (n <= 0 && errno != EPIPE && errno != EINTR)
			break;
	}
	for (;;)
		pause();
}

/*
 * Starts a program of the newer Android, whose root is init's once it has switched. With a domain,
 * in that SELinux domain: under an enforcing policy the services answer `su`, as with adb root, and
 * not the domain this process is left in.
 */
static pid_t in_android(int in, int out, const char *const argv[], const char *domain)
{
	pid_t pid = fork();

	if (pid)
		return pid;
	if (chroot("/proc/1/root") || chdir("/"))
		_exit(126);
	if (in >= 0)
		dup2(in, 0);
	dup2(out, 1);
	dup2(out, 2);
	if (domain) {
		int exec = open("/proc/self/attr/exec", O_WRONLY | O_CLOEXEC);

		if (exec < 0 || write(exec, domain, strlen(domain)) < 0)
			say("FAILED to set the domain of ", argv[0]);
	}
	execv(argv[0], (char *const *)argv);
	_exit(127);
}

static long property_number(const char *name)
{
	const char *const argv[] = { "/system/bin/getprop", name, NULL };
	char got[32] = "";
	int pipes[2];
	pid_t pid;

	if (pipe(pipes))
		return 0;
	pid = in_android(-1, pipes[1], argv, NULL);
	close(pipes[1]);
	if (read(pipes[0], got, sizeof(got) - 1) < 0)
		got[0] = 0;
	close(pipes[0]);
	waitpid(pid, NULL, 0);
	return atol(got);
}

/* one command's output in a file; a hung command must not hold up the reboot */
static void save(const char *file, const char *const argv[], int in, int seconds, const char *domain)
{
	int out = create(file, O_TRUNC), i;
	pid_t pid = in_android(in, out, argv, domain);

	close(out);
	for (i = 0; i < seconds * 10; i++) {
		if (waitpid(pid, NULL, WNOHANG))
			return;
		usleep(100000);
	}
	kill(pid, SIGKILL);
}

/* the ramdisk's probe.sh, if it has one, run by the booted Android's shell */
static void probe(void)
{
	static const char *const sh[] = { "/system/bin/sh", NULL };
	int script = open("/probe.sh", O_RDONLY | O_CLOEXEC);

	if (script < 0)
		return;
	say("probing what works", "");
	save("probe.txt", sh, script, 180, "u:r:su:s0");
	close(script);
}

static long uptime(void)
{
	struct timespec now;

	clock_gettime(CLOCK_MONOTONIC, &now);
	return now.tv_sec;
}

/* a number given on the kernel command line as <name>=, or the default */
static long given(const char *name, long otherwise)
{
	const char *found = strstr(command_line(), name);

	return found ? atol(found + strlen(name)) : otherwise;
}

/*
 * Keeps logcat, waits for the boot to complete or for the deadline, leaves the booted Android up for
 * `linger` seconds (longer for a person to try it), saves the state, reboots.
 */
static void collect(long deadline, long linger)
{
	static const char *const logcat[] = { "/system/bin/logcat", "-b", "all", NULL };
	static const char *const getprop[] = { "/system/bin/getprop", NULL };
	static const char *const ps[] = { "/system/bin/ps", "-A", "-o", "PID,PPID,RSS,NAME", NULL };
	static const char *const meminfo[] = { "/system/bin/cat", "/proc/meminfo", NULL };
	static const char *const blocks[] = { "/system/bin/ls", "-lR", "/dev/block", NULL };
	static const char *const screen[] = { "/system/bin/screencap", "-p", NULL };
	long start = uptime(), booted = 0;
	pid_t log = 0;

	/* logcat is appended to, so that it can be restarted, and only a completed boot writes
	 * probe.txt: neither may be the last run's */
	unlink(OUT_DIR "/logcat.txt");
	unlink(OUT_DIR "/probe.txt");

	while (uptime() - start < deadline && (!booted || uptime() - booted < linger)) {
		sleep(5);
		if (access("/proc/1/root/dev/socket/logdr", F_OK))
			continue; /* init has not switched root, or logd is not up */
		if (!log || waitpid(log, NULL, WNOHANG) == log) {
			int out = create("logcat.txt", O_APPEND);

			log = in_android(-1, out, logcat, NULL);
			close(out);
		}
		if (!booted && property_number("sys.boot_completed") == 1) {
			booted = uptime();
			say("boot completed", "");
			probe();
		}
		/* restarting over and over gets it no further */
		if (!booted && property_number("sys.system_server.start_count") > 3)
			break;
	}
	say(booted ? "saving the state" : "no boot_completed", "");
	save("getprop.txt", getprop, -1, 30, NULL);
	save("ps.txt", ps, -1, 30, NULL);
	save("meminfo.txt", meminfo, -1, 30, NULL);
	save("blocks.txt", blocks, -1, 30, NULL);
	save("screen.png", screen, -1, 30, "u:r:su:s0");
	clear_recovery_command();
	reboot_now("done");
}

/* children that keep the logs and reboot in the end, whatever the newer Android does */
static void watch_boot(void)
{
	long deadline = given("m9s.deadline=", BOOT_DEADLINE_S), linger = given("m9s.linger=", 90);
	struct sigaction last_resort = { .sa_handler = boot_deadline };

	if (fork())
		return;
	if (!fork())
		copy_kernel_log();
	/* should a command hang the collector */
	sigaction(SIGALRM, &last_resort, NULL);
	alarm(deadline + 200);
	collect(deadline, linger);
}

static void attach(const char *image, const char *loop, int mode)
{
	int file = open(image, mode), dev = open(loop, mode);

	must(file < 0, image);
	must(dev < 0 || ioctl(dev, LOOP_SET_FD, file), loop);
	close(file);
	close(dev);
}

static void node(const char *path, mode_t mode, int major, int minor)
{
	must(mknod(path, S_IFCHR | mode, makedev(major, minor)), path);
}

/*
 * Android wants a factory reset protection partition. A blank one, which it formats itself, so that
 * the real one is left alone.
 */
static void add_frp(void)
{
	int fd = open(BOOT_DIR "/frp.img", O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);

	must(fd < 0 || ftruncate(fd, FRP_BYTES), "making frp.img");
	close(fd);
	attach(BOOT_DIR "/frp.img", "/dev/loop2", O_RDWR);
	mkdir("/newroot/dev/block", 0755);
	mkdir("/newroot/dev/block/by-name", 0755);
	must(mknod("/newroot/dev/block/by-name/frp", S_IFBLK | 0660, makedev(7, 2)) ||
		     chown("/newroot/dev/block/by-name/frp", AID_SYSTEM, AID_SYSTEM),
	     "/dev/block/by-name/frp");
}

/* the newer Android runs as root: keep it off the real partitions, the bootloader's among them */
static void protect_nand(void)
{
	char data[64], misc[64], path[64] = "/dev/nand0";
	int i, fd, on = 1;

	must(partition("UDISK", data, sizeof(data)) || partition("misc", misc, sizeof(misc)),
	     "no partition list");
	for (i = 1; i < 32; i++) {
		if (strcmp(path, data) && strcmp(path, misc) && !access(path, F_OK)) {
			fd = open(path, O_RDONLY | O_CLOEXEC);
			must(fd < 0 || ioctl(fd, BLKROSET, &on), path);
			close(fd);
		}
		snprintf(path, sizeof(path), "/dev/nand0p%d", i);
	}
}

/*
 * What the test adds to the policy. Its processes stay in the `kernel` domain: make that one
 * permissive, and no other, so that an enforcing boot shows what Android itself is refused. Then what
 * only the test needs: data.img and frp.img are loop devices, which the policy lets nobody format or
 * label as the partition they stand in for. Last, what an installed system needs too: the
 * vndservicemanager stand-in (m9s.rc) runs as servicemanager.
 */
#define TEST_POLICY                                                                                   \
	"\n(typepermissive kernel)\n"                                                                 \
	"(allow e2fs loop_device (blk_file (ioctl read write getattr lock append open)))\n"           \
	"(allow fsck loop_device (blk_file (ioctl read write getattr lock append open)))\n"           \
	"(allow init frp_block_device (blk_file (relabelto)))\n"                                      \
	"(allow servicemanager vndbinder_device (chr_file (ioctl read write getattr map open)))\n"    \
	"(allow servicemanager nonplat_service_contexts_file (file (read getattr map open)))\n"

/* init compiles the policy from these files */
static void free_the_test(void)
{
	static const char path[] = "/newroot/system/etc/selinux/plat_sepolicy.cil";
	static char buffer[65536];
	int from = open(path, O_RDONLY | O_CLOEXEC);
	int to = open("/plat_sepolicy.cil", O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
	ssize_t n;

	must(from < 0 || to < 0, "copying the SELinux policy");
	while ((n = read(from, buffer, sizeof(buffer))) > 0)
		must(write(to, buffer, n) != n, "copying the SELinux policy");
	must(n < 0 || dprintf(to, TEST_POLICY) < 0, "copying the SELinux policy");
	close(from);
	close(to);
	must(mount("/plat_sepolicy.cil", path, NULL, MS_BIND, NULL), "replacing the SELinux policy");
}

/*
 * Do what Android 12.1's first-stage init does (system/core init/first_stage_init.cpp), with the
 * system image as the root, and hand over to its second step.
 */
static void prepare_test(void)
{
	char path[64];
	int fd;

	/* first, so that whatever fails from here on reboots into the installed Android */
	clear_recovery_command();
	must(partition("UDISK", path, sizeof(path)) || wait_for(path), "no data partition");
	mkdir("/store", 0755);
	must(mount(path, "/store", "f2fs", MS_NOATIME, NULL), "mounting the data partition");

	mkdir(OUT_DIR, 0755);
	/* a result from this run already: Android came back to recovery, so let it go on */
	if (!access(OUT_DIR "/result.txt", F_OK))
		reboot_now("already tried once");
	/* close-on-exec: the newer Android must not inherit the file */
	fd = create("result.txt", O_APPEND | O_SYNC);
	must(fd < 0, "opening result.txt");
	dup2(fd, 1);
	dup2(fd, 2);
	watch_boot();

	/* every run is a first boot. Zeroes: Android's fs_mgr formats it (`formattable` in the fstab) */
	fd = open(BOOT_DIR "/data.img", O_WRONLY | O_CREAT | O_TRUNC, 0600);
	must(fd < 0 || ftruncate(fd, DATA_BYTES), "making data.img");
	close(fd);
	attach(BOOT_DIR "/system.img", "/dev/loop0", O_RDONLY);
	attach(BOOT_DIR "/data.img", "/dev/loop1", O_RDWR);
}

static void boot_android(void)
{
	static const gid_t readproc = 3009;
	char system[64] = "/dev/loop0", path[64];
	int fd;

	if (!installed)
		prepare_test();
	else
		must(partition("system", system, sizeof(system)) || wait_for(system),
		     "no system partition");
	mkdir("/newroot", 0755);
	must(mount(system, "/newroot", "ext4", MS_RDONLY, NULL), "mounting the system");
	must(partition("vendor", path, sizeof(path)) || wait_for(path), "no vendor partition");
	must(mount(path, "/newroot/vendor", "ext4", MS_RDONLY, NULL), "mounting vendor");
	/*
	 * The vendor's fstab names the installed Android's data partition: the test's mounts data.img
	 * instead and knows no misc and no SD card, so Android cannot touch them
	 */
	if (!installed) {
		must(mount("/fstab", "/newroot/vendor/etc/fstab.sun8iw15p1", NULL, MS_BIND, NULL),
		     "replacing the vendor's fstab");
		free_the_test();
	}
	must(load_binder(), "no 64-bit binder");

	umask(0);
	must(mount("tmpfs", "/newroot/dev", "tmpfs", MS_NOSUID, "mode=0755"), "/dev");
	mkdir("/newroot/dev/pts", 0755);
	mkdir("/newroot/dev/socket", 0755);
	mkdir("/newroot/dev/dm-user", 0755);
	must(mount("devpts", "/newroot/dev/pts", "devpts", 0, NULL), "/dev/pts");
	must(mount("proc", "/newroot/proc", "proc", 0, "hidepid=2,gid=3009"), "/proc");
	chmod("/newroot/proc/cmdline", 0440);
	must(setgroups(1, &readproc), "setgroups");
	must(mount("sysfs", "/newroot/sys", "sysfs", 0, NULL), "/sys");
	must(mount("selinuxfs", "/newroot/sys/fs/selinux", "selinuxfs", 0, NULL), "selinuxfs");
	node("/newroot/dev/kmsg", 0600, 1, 11);
	node("/newroot/dev/random", 0666, 1, 8);
	node("/newroot/dev/urandom", 0666, 1, 9);
	node("/newroot/dev/ptmx", 0666, 5, 2);
	node("/newroot/dev/null", 0666, 1, 3);
	must(mount("tmpfs", "/newroot/mnt", "tmpfs", MS_NOEXEC | MS_NOSUID | MS_NODEV,
		   "mode=0755,uid=0,gid=1000"), "/mnt");
	mkdir("/newroot/mnt/vendor", 0755);
	mkdir("/newroot/mnt/product", 0755);
	must(mount("tmpfs", "/newroot/debug_ramdisk", "tmpfs", MS_NOEXEC | MS_NOSUID | MS_NODEV,
		   "mode=0755"), "/debug_ramdisk");
	must(mount("tmpfs", "/newroot/second_stage_resources", "tmpfs",
		   MS_NOEXEC | MS_NOSUID | MS_NODEV, "mode=0755"), "/second_stage_resources");
	mkdir("/newroot/second_stage_resources/system", 0755);
	mkdir("/newroot/second_stage_resources/system/etc", 0755);
	mkdir("/newroot/second_stage_resources/system/etc/ramdisk", 0755);
	close(open(RAMDISK_PROP, O_WRONLY | O_CREAT, 0644));
	must(mount("/m9s.prop", RAMDISK_PROP, NULL, MS_BIND, NULL), "/m9s.prop");
	if (!installed) {
		add_frp();
		protect_nand();
	}

	say("handing over to Android's init", "");
	must(chdir("/newroot") || mount(".", "/", NULL, MS_MOVE, NULL) || chroot(".") || chdir("/"),
	     "switching root");
	/* close-on-exec: zygote aborts over a file it does not know, such as a second /dev/kmsg */
	fd = open("/dev/null", O_RDONLY | O_CLOEXEC);
	dup2(fd, 0);
	fd = open("/dev/kmsg", O_WRONLY | O_CLOEXEC);
	dup2(fd, 1);
	dup2(fd, 2);
	clearenv();
	setenv("PATH", "/system/bin:/system/xbin:/vendor/bin", 1);
	execl("/system/bin/init", "/system/bin/init", "selinux_setup", (char *)NULL);
	must(1, "starting /system/bin/init");
}

int main(void)
{
	mkdir("/proc", 0755);
	mkdir("/sys", 0755);
	mkdir("/dev", 0755);
	mount("proc", "/proc", "proc", 0, NULL);
	mount("sysfs", "/sys", "sysfs", 0, NULL);
	mount("devtmpfs", "/dev", "devtmpfs", 0, "mode=0755");
	installed = !!strstr(command_line(), "m9s.boot_system");
	if (installed || strstr(command_line(), "m9s.boot_android")) {
		int kmsg = open("/dev/kmsg", O_WRONLY | O_CLOEXEC);

		dup2(kmsg, 1);
		dup2(kmsg, 2);
		boot_android();
		return 1;
	}
	open_results();
	clear_recovery_command();
	say_builtin_devices();

	if (fork() == 0) {
		sleep(DEADLINE_S);
		say("deadline, rebooting", "");
		sync();
		reboot(RB_AUTOBOOT);
	}

	load_binder();
	run("/binder-test", "binder");
	run("/binder-test", "hwbinder");
	run("/binder-test", "vndbinder");
	reboot_now("done");
	return 1;
}
