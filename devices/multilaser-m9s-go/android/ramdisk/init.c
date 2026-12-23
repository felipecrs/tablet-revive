// SPDX-License-Identifier: GPL-2.0
/*
 * The test ramdisk's init: load binder64.ko under the usual binder names (the built-in driver is
 * renamed by binder.devices= on the command line), run binder-test on all three, and reboot.
 * It writes nothing but the recovery command in misc, which it clears. Results go to the kernel
 * log, which pstore keeps across the reboot.
 */
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <unistd.h>

#define DEADLINE_S 90

static void say(const char *what, const char *detail)
{
	/* <1> passes any console loglevel, so pstore's console log keeps the line */
	dprintf(1, "<1>m9s-init: %s %s\n", what, detail);
}

/* "partitions=name@device:name@device..." on the command line, set by U-Boot */
static int partition(const char *name, char *path, size_t size)
{
	static char cmdline[4096];
	char key[32], *at;
	int fd = open("/proc/cmdline", O_RDONLY);
	ssize_t n = read(fd, cmdline, sizeof(cmdline) - 1);

	close(fd);
	if (n <= 0 || !(at = strstr(cmdline, " partitions=")))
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

/* a failed run must not come back to recovery on the next boot */
static void clear_recovery_command(void)
{
	static const char zero[2048];
	char path[64], command[33] = "";
	int fd;

	if (partition("misc", path, sizeof(path)) || (fd = open(path, O_RDWR)) < 0 ||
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

int main(void)
{
	int log, module;

	mkdir("/proc", 0755);
	mkdir("/sys", 0755);
	mkdir("/dev", 0755);
	mount("proc", "/proc", "proc", 0, NULL);
	mount("sysfs", "/sys", "sysfs", 0, NULL);
	mount("devtmpfs", "/dev", "devtmpfs", 0, "mode=0755");
	log = open("/dev/kmsg", O_WRONLY);
	dup2(log, 1);
	dup2(log, 2);
	clear_recovery_command();

	if (fork() == 0) {
		sleep(DEADLINE_S);
		say("deadline, rebooting", "");
		reboot(RB_AUTOBOOT);
	}

	module = open("/binder64.ko", O_RDONLY);
	if (syscall(SYS_finit_module, module, "devices=binder,hwbinder,vndbinder", 0)) {
		say("FAILED to load binder64.ko:", strerror(errno));
	} else {
		run("/binder-test", "binder");
		run("/binder-test", "hwbinder");
		run("/binder-test", "vndbinder");
	}
	say("done, rebooting", "");
	sync();
	sleep(2);
	reboot(RB_AUTOBOOT);
	return 1;
}
