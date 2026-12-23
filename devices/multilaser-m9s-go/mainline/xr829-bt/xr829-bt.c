// SPDX-License-Identifier: GPL-2.0-or-later
/*
 * Bluetooth on the XRadio XR829's UART: load the firmware through the chip's ROM
 * and attach the chip to the kernel's hci_uart.
 *
 *   xr829-bt [-a aa:bb:cc:dd:ee:ff] [-f firmware] [tty]
 *       load, attach and stay: hci0 lives as long as this process does, which is until its
 *       rfkill is blocked and unblocked (start it again then)
 *   xr829-bt scan
 *       bring hci0 up and count the LE advertisers heard in 5 s
 *
 * The protocol is that of hciattach_xradio.c, Copyright (C) 2018 Xradio
 * Technology Co., Ltd. (GPL-2.0-or-later), as published in
 * https://github.com/CrealityTech/sonic_pad_os.
 */
#define _DEFAULT_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <glob.h>
#include <linux/rfkill.h>
#include <poll.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/random.h>
#include <sys/socket.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

#define FIRMWARE	"/lib/firmware/fw_xr829_bt.bin"
#define TTY		"/dev/ttyS1"
#define FAST		B1500000
#define FAST_BAUD	1500000u

/* ROM commands */
#define SEQWR		0x09
#define SETUART		0x10
#define SETPC		0x13

/* from drivers/bluetooth/hci_uart.h and include/net/bluetooth, not in the uapi headers */
#define N_HCI		15
#define HCIUARTSETPROTO	_IOW('U', 200, int)
#define HCI_UART_H4	0
#define HCIDEVUP	_IOW('H', 201, int)
#define BTPROTO_HCI	1
#define SOL_HCI		0
#define HCI_FILTER	2

static void msleep(unsigned int ms)
{
	usleep(ms * 1000);
}

static void die(const char *what)
{
	perror(what);
	exit(1);
}

/* Up to len bytes, as many as arrive before timeout_ms of silence. */
static int read_some(int fd, uint8_t *buf, int len, int timeout_ms)
{
	struct pollfd p = { .fd = fd, .events = POLLIN };
	int got = 0;

	while (got < len && poll(&p, 1, timeout_ms) > 0) {
		int n = read(fd, buf + got, len - got);

		if (n <= 0)
			break;
		got += n;
	}
	return got;
}

static void write_all(int fd, const uint8_t *buf, int len)
{
	while (len > 0) {
		int n = write(fd, buf, len);

		if (n < 0)
			die("write");
		buf += n;
		len -= n;
	}
}

static void tty_set(int fd, speed_t speed, int flow)
{
	struct termios t;

	if (tcgetattr(fd, &t))
		die("tcgetattr");
	cfmakeraw(&t);
	t.c_cflag |= CLOCAL | CREAD;
	t.c_cflag &= ~CRTSCTS;
	if (flow)
		t.c_cflag |= CRTSCTS;
	cfsetspeed(&t, speed);
	if (tcsetattr(fd, TCSANOW, &t))
		die("tcsetattr");
	tcflush(fd, TCIOFLUSH);
}

/* the "soft" file of the rfkill that drives the chip's reset */
static char soft[64];

static void find_rfkill(void)
{
	glob_t g;
	size_t i;
	int fd;

	if (!soft[0]) {
		if (glob("/sys/class/rfkill/*/type", 0, NULL, &g))
			die("no rfkill");
		for (i = 0; i < g.gl_pathc; i++) {
			char type[16] = "";

			fd = open(g.gl_pathv[i], O_RDONLY);
			if (fd < 0 || read(fd, type, sizeof(type) - 1) < 0)
				die(g.gl_pathv[i]);
			close(fd);
			if (!strcmp(type, "bluetooth\n"))
				snprintf(soft, sizeof(soft), "%.*ssoft",
					 (int)(strlen(g.gl_pathv[i]) - 4), g.gl_pathv[i]);
		}
		globfree(&g);
		if (!soft[0]) {
			fprintf(stderr, "no bluetooth rfkill\n");
			exit(1);
		}
	}
}

static int blocked_now(void)
{
	int fd = open(soft, O_RDONLY);
	char c = '0';

	if (fd < 0 || read(fd, &c, 1) != 1)
		die(soft);
	close(fd);
	return c == '1';
}

/* Hold the Bluetooth reset through its rfkill and release it. */
static void reset_chip(void)
{
	int fd = open(soft, O_WRONLY);

	if (fd < 0 || write(fd, "1", 1) != 1)
		die(soft);
	msleep(500);
	if (write(fd, "0", 1) != 1)
		die(soft);
	close(fd);
	/* the ROM does not answer at once */
	msleep(150);
}

/* The ROM sets its rate from 0x55 bytes and answers "OK". */
static int sync_rom(int fd)
{
	uint8_t last[2] = { 0, 0 }, c;
	int i;

	tcflush(fd, TCIOFLUSH);
	for (i = 0; i < 100; i++) {
		write_all(fd, (const uint8_t *)"U", 1);
		msleep(20);
		while (read_some(fd, &c, 1, 0) == 1) {
			last[0] = last[1];
			last[1] = c;
			if (!memcmp(last, "OK", 2) || !memcmp(last, "KO", 2))
				return 0;
		}
	}
	return -1;
}

static uint16_t sum16(const uint8_t *p, size_t len)
{
	uint16_t sum = 0;
	size_t i;

	for (i = 0; i + 1 < len; i += 2)
		sum += p[i] | p[i + 1] << 8;
	if (len & 1)
		sum += p[len - 1];
	return sum;
}

static void reverse(uint8_t *p, int len)
{
	int i;

	for (i = 0; i < len / 2; i++) {
		uint8_t t = p[i];

		p[i] = p[len - 1 - i];
		p[len - 1 - i] = t;
	}
}

struct arg {
	uint32_t value;
	int size;
};

/*
 * A command: "BROM", flags, version, checksum, payload length, then the command
 * byte and its arguments. The checksum is over the packet with its numbers
 * little-endian and the checksum zero; on the wire the numbers are big-endian.
 * Returns the packet's length.
 */
static int brom_packet(uint8_t *p, uint8_t cmd, const struct arg *args, int n)
{
	int len = 13, i, b, off;
	uint16_t sum;

	memcpy(p, "BROM\x04\0\0\0\0\0\0\0", 12);
	p[12] = cmd;
	for (i = 0; i < n; i++)
		for (b = 0; b < args[i].size; b++)
			p[len++] = args[i].value >> (8 * b);
	p[8] = len - 12;
	sum = ~sum16(p, len);
	p[6] = sum >> 8;
	p[7] = sum;
	reverse(p + 8, 4);
	for (i = 0, off = 13; i < n; off += args[i].size, i++)
		reverse(p + off, args[i].size);
	return len;
}

/* The ROM's answer: a header without payload, and one more byte on an error. */
static int brom_ack(int fd)
{
	uint8_t r[13], h[12];

	if (read_some(fd, r, 12, 2000) != 12 || memcmp(r, "BROM", 4)) {
		fprintf(stderr, "no answer from the ROM\n");
		return -1;
	}
	if (r[4] & 1) {
		if (read_some(fd, r + 12, 1, 100) != 1)
			r[12] = 0;
		fprintf(stderr, "ROM error %u\n", r[12]);
		return -1;
	}
	memcpy(h, r, 12);
	reverse(h + 6, 2);
	if (!(r[4] & 2) || r[8] || r[9] || r[10] || r[11] || ((r[4] & 4) && sum16(h, 12) != 0xffff)) {
		fprintf(stderr, "bad answer from the ROM\n");
		return -1;
	}
	return 0;
}

static int brom(int fd, uint8_t cmd, const struct arg *args, int n)
{
	uint8_t p[32];
	int len = brom_packet(p, cmd, args, n);

	tcflush(fd, TCIOFLUSH);
	write_all(fd, p, len);
	return brom_ack(fd);
}

static int load_firmware(int fd, const char *path)
{
	uint8_t chunk[1024];
	uint32_t addr = 0;
	size_t n;
	FILE *f = fopen(path, "rb");

	if (!f)
		die(path);
	while ((n = fread(chunk, 1, sizeof(chunk), f)) > 0) {
		const struct arg args[] = { { addr, 4 }, { n, 4 }, { (uint16_t)~sum16(chunk, n), 2 } };

		if (brom(fd, SEQWR, args, 3))
			return -1;
		write_all(fd, chunk, n);
		if (brom_ack(fd))
			return -1;
		addr += n;
	}
	fclose(f);
	printf("firmware: %u bytes\n", addr);
	return addr ? 0 : -1;
}

/* An HCI command on the UART, and its Command Complete. */
static int hci_uart_cmd(int fd, uint16_t opcode, const uint8_t *par, uint8_t len)
{
	uint8_t p[4 + 16] = { 1, opcode & 0xff, opcode >> 8, len }, e[3 + 255];

	if (len)
		memcpy(p + 4, par, len);
	tcflush(fd, TCIOFLUSH);
	write_all(fd, p, 4 + len);
	for (;;) {
		if (read_some(fd, e, 3, 1000) != 3 || e[0] != 4 || read_some(fd, e + 3, e[2], 1000) != e[2])
			return -1;
		if (e[1] == 0x0e && e[2] >= 4 && (e[4] | e[5] << 8) == opcode)
			return e[6] ? -1 : 0;
	}
}

/*
 * Blocking that rfkill (Cheip's Bluetooth switch, airplane mode) resets the chip and loses its
 * firmware. Returns once it was blocked and unblocked again, for the service to start us afresh.
 */
static void wait_for_unblock(void)
{
	unsigned int idx = atoi(strstr(soft, "rfkill/rfkill") + strlen("rfkill/rfkill"));
	struct rfkill_event e;
	int blocked = 0;
	int fd = open("/dev/rfkill", O_RDONLY);

	if (fd < 0)
		die("/dev/rfkill");
	while (read(fd, &e, sizeof(e)) >= (ssize_t)RFKILL_EVENT_SIZE_V1) {
		if (e.idx != idx)
			continue;
		if (blocked && !e.soft) {
			close(fd);
			return;
		}
		blocked = e.soft;
	}
	die("/dev/rfkill");
}

static int attach(const char *tty, const char *firmware, const uint8_t *addr)
{
	const struct arg uart = { 0x03000000 | FAST_BAUD, 4 }, entry = { 0, 4 };
	const uint8_t baud[4] = { FAST_BAUD & 0xff, (FAST_BAUD >> 8) & 0xff, FAST_BAUD >> 16, 0 };
	uint8_t bdaddr[9] = { 0x02, 0x00, 0x06 };
	int fd = -1, flow = 1, ldisc = N_HCI, try;

	find_rfkill();
	/* switched off before we got here: leave the chip in reset until it is switched on */
	if (blocked_now())
		wait_for_unblock();

	/* a first try after boot can go unanswered; reopening the port helps */
	for (try = 0; try < 3; try++) {
		if (fd >= 0)
			close(fd);
		fd = open(tty, O_RDWR | O_NOCTTY);
		if (fd < 0)
			die(tty);
		tty_set(fd, B115200, 0);
		reset_chip();
		if (!sync_rom(fd))
			break;
		fprintf(stderr, "no answer to the sync (try %d)\n", try + 1);
	}
	if (try == 3)
		return 1;

	if (brom(fd, SETUART, &uart, 1))
		return 1;
	tty_set(fd, FAST, 0);
	if (sync_rom(fd)) {
		fprintf(stderr, "no answer at %u baud\n", FAST_BAUD);
		return 1;
	}
	if (load_firmware(fd, firmware) || brom(fd, SETPC, &entry, 1))
		return 1;
	/* the firmware boots, at 115200 again */
	msleep(300);
	tty_set(fd, B115200, flow);
	if (hci_uart_cmd(fd, 0x0c03, NULL, 0)) {
		flow = 0;
		tty_set(fd, B115200, flow);
		if (hci_uart_cmd(fd, 0x0c03, NULL, 0)) {
			fprintf(stderr, "the firmware does not answer HCI\n");
			return 1;
		}
	}
	printf("firmware running, flow control %s\n", flow ? "on" : "off");

	/* the vendor's own commands: the rate, then the address */
	if (hci_uart_cmd(fd, 0xfc18, baud, sizeof(baud)))
		return 1;
	tty_set(fd, FAST, flow);
	msleep(100);
	memcpy(bdaddr + 3, addr, 6);
	if (hci_uart_cmd(fd, 0xfc0a, bdaddr, sizeof(bdaddr)) || hci_uart_cmd(fd, 0x0c03, NULL, 0)) {
		fprintf(stderr, "could not set the address\n");
		return 1;
	}

	if (ioctl(fd, TIOCSETD, &ldisc) || ioctl(fd, HCIUARTSETPROTO, HCI_UART_H4))
		die("hci_uart");
	printf("attached\n");
	fflush(stdout);
	wait_for_unblock();
	printf("unblocked after a block: the firmware has to be loaded again\n");
	return 0;
}

static void hci_send(int s, uint16_t opcode, const uint8_t *par, uint8_t len)
{
	uint8_t p[4 + 16] = { 1, opcode & 0xff, opcode >> 8, len };

	memcpy(p + 4, par, len);
	if (write(s, p, 4 + len) != 4 + len)
		die("HCI command");
}

static int scan(void)
{
	struct {
		unsigned short family, dev, channel;
	} sa = { AF_BLUETOOTH, 0, 0 };
	/* events only: Command Complete (0x0e) and LE Meta (0x3e) */
	const struct {
		uint32_t type_mask, event_mask[2];
		uint16_t opcode;
	} filter = { 1 << 4, { 1 << 0x0e, 1 << (0x3e - 32) }, 0 };
	/* passive, every 10 ms for 10 ms, public address, everyone */
	const uint8_t params[7] = { 0, 0x10, 0, 0x10, 0, 0, 0 };
	const uint8_t on[2] = { 1, 0 }, off[2] = { 0, 0 };
	uint8_t seen[64][6], e[260];
	int s, n = 0, i, len;
	time_t end;

	s = socket(AF_BLUETOOTH, SOCK_RAW, BTPROTO_HCI);
	if (s < 0)
		die("HCI socket");
	if (ioctl(s, HCIDEVUP, 0) && errno != EALREADY)
		die("hci0 up");
	if (bind(s, (struct sockaddr *)&sa, sizeof(sa)) ||
	    setsockopt(s, SOL_HCI, HCI_FILTER, &filter, sizeof(filter)))
		die("HCI socket");

	hci_send(s, 0x200b, params, sizeof(params));
	hci_send(s, 0x200c, on, sizeof(on));
	for (end = time(NULL) + 5; time(NULL) < end;) {
		struct pollfd p = { .fd = s, .events = POLLIN };

		if (poll(&p, 1, 200) <= 0)
			continue;
		len = read(s, e, sizeof(e));
		/* 04 3e len 02(advertising report) count type addr_type addr[6] */
		if (len < 13 || e[1] != 0x3e || e[3] != 0x02)
			continue;
		for (i = 0; i < n && memcmp(seen[i], e + 7, 6); i++)
			;
		if (i == n && n < 64)
			memcpy(seen[n++], e + 7, 6);
	}
	hci_send(s, 0x200c, off, sizeof(off));
	printf("hci0 up, %d LE advertisers heard\n", n);
	return 0;
}

/* The packets of two commands, worked out by hand from the vendor's formula. */
static void self_check(void)
{
	static const uint8_t setpc[] = "BROM\x04\x00\x60\x52\x00\x00\x00\x05\x13\x00\x00\x00\x00";
	static const uint8_t setuart[] = "BROM\x04\x00\xe9\x6f\x00\x00\x00\x05\x10\x03\x16\xe3\x60";
	const struct arg pc = { 0, 4 }, uart = { 0x03000000 | FAST_BAUD, 4 };
	uint8_t p[32];

	if (brom_packet(p, SETPC, &pc, 1) != 17 || memcmp(p, setpc, 17) ||
	    brom_packet(p, SETUART, &uart, 1) != 17 || memcmp(p, setuart, 17)) {
		fprintf(stderr, "packet self-check failed\n");
		exit(1);
	}
}

int main(int argc, char **argv)
{
	const char *tty = TTY, *firmware = FIRMWARE, *given = NULL;
	uint8_t addr[6];
	int opt, i;

	self_check();
	while ((opt = getopt(argc, argv, "a:f:")) != -1) {
		if (opt == 'a')
			given = optarg;
		else if (opt == 'f')
			firmware = optarg;
		else
			return 2;
	}
	if (optind < argc && !strcmp(argv[optind], "scan"))
		return scan();
	if (optind < argc)
		tty = argv[optind];

	if (given) {
		/* the address goes to the chip least significant byte first */
		if (sscanf(given, "%hhx:%hhx:%hhx:%hhx:%hhx:%hhx", &addr[5], &addr[4],
			   &addr[3], &addr[2], &addr[1], &addr[0]) != 6) {
			fprintf(stderr, "not an address: %s\n", given);
			return 2;
		}
	} else {
		/* the chip has none of its own: a random, locally administered one */
		for (i = 0; getrandom(addr, sizeof(addr), 0) != sizeof(addr); i++)
			if (i > 10)
				die("getrandom");
		addr[5] = (addr[5] | 0x02) & ~0x01;
	}
	return attach(tty, firmware, addr);
}
