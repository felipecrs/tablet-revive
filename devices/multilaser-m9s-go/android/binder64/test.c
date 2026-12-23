// SPDX-License-Identifier: GPL-2.0
/*
 * Self-check for binder64.ko, run as root: binder-test [name]   (default binder64)
 *
 * A child calls the parent, which is the context manager, with a file descriptor and a
 * scatter-gather buffer, and the parent gets the child's SELinux label with the call and replies. Then the shrinker frees the parent's pages.
 * Uses the 64-bit protocol, as Android 8 and later do on a 64-bit binder driver.
 */
#include <sys/types.h> /* binder.h uses pid_t and uid_t */

#include <fcntl.h>
#include <linux/android/binder.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <unistd.h>

#define CHECK(x)                                                            \
	do {                                                                \
		if (!(x)) {                                                 \
			printf("FAIL line %d: %s\n", __LINE__, #x);         \
			fflush(stdout);                                     \
			_exit(1);                                           \
		}                                                           \
	} while (0)

#define MAP_SIZE (128 * 1024)
#define U(p) ((binder_uintptr_t)(uintptr_t)(p))
static const char TEXT[] = "scatter-gather buffer";

static int open_binder(const char *name)
{
	char path[64];
	struct binder_version v;
	int fd;

	snprintf(path, sizeof(path), "/dev/%s", name);
	fd = open(path, O_RDWR | O_CLOEXEC);
	CHECK(fd >= 0);
	CHECK(ioctl(fd, BINDER_VERSION, &v) == 0);
	CHECK(v.protocol_version == 8);
	CHECK(mmap(NULL, MAP_SIZE, PROT_READ, MAP_PRIVATE, fd, 0) != MAP_FAILED);
	return fd;
}

static void send(int fd, uint32_t cmd, const void *arg, size_t size)
{
	uint8_t buf[sizeof(cmd) + sizeof(struct binder_transaction_data_sg)];
	struct binder_write_read bwr = { .write_size = sizeof(cmd) + size, .write_buffer = U(buf) };

	memcpy(buf, &cmd, sizeof(cmd));
	memcpy(buf + sizeof(cmd), arg, size);
	CHECK(ioctl(fd, BINDER_WRITE_READ, &bwr) == 0);
	CHECK(bwr.write_consumed == bwr.write_size);
}

/* read until the wanted return arrives */
static void wait_for(int fd, uint32_t want, void *out, size_t size)
{
	for (;;) {
		uint8_t buf[256], *p = buf;
		struct binder_write_read bwr = { .read_size = sizeof(buf), .read_buffer = U(buf) };
		uint32_t cmd;

		CHECK(ioctl(fd, BINDER_WRITE_READ, &bwr) == 0);
		while (p < buf + bwr.read_consumed) {
			memcpy(&cmd, p, sizeof(cmd));
			p += sizeof(cmd);
			CHECK(cmd != BR_FAILED_REPLY && cmd != BR_DEAD_REPLY && cmd != BR_ERROR);
			CHECK(cmd != BR_TRANSACTION); /* one without the label */
			if (cmd == want) {
				if (out)
					memcpy(out, p, size);
				return;
			}
			p += _IOC_SIZE(cmd);
		}
	}
}

static void client(const char *name)
{
	int fd = open_binder(name), pipefd[2];
	struct {
		struct binder_fd_object file;
		struct binder_buffer_object text;
	} data;
	binder_size_t offsets[2] = { 0, sizeof(data.file) };
	struct binder_transaction_data_sg sg;
	struct binder_transaction_data reply;
	uint32_t answer;

	CHECK(pipe(pipefd) == 0);
	CHECK(write(pipefd[1], "pipe", 4) == 4);
	memset(&data, 0, sizeof(data));
	data.file.hdr.type = BINDER_TYPE_FD;
	data.file.fd = pipefd[0];
	data.text.hdr.type = BINDER_TYPE_PTR;
	data.text.buffer = U(TEXT);
	data.text.length = sizeof(TEXT);

	memset(&sg, 0, sizeof(sg));
	sg.transaction_data.target.handle = 0;
	sg.transaction_data.code = 42;
	sg.transaction_data.data_size = sizeof(data);
	sg.transaction_data.offsets_size = sizeof(offsets);
	sg.transaction_data.data.ptr.buffer = U(&data);
	sg.transaction_data.data.ptr.offsets = U(offsets);
	sg.buffers_size = (sizeof(TEXT) + 7) & ~7;
	send(fd, BC_TRANSACTION_SG, &sg, sizeof(sg));
	wait_for(fd, BR_REPLY, &reply, sizeof(reply));
	CHECK(reply.data_size == sizeof(answer));
	memcpy(&answer, (void *)(uintptr_t)reply.data.ptr.buffer, sizeof(answer));
	CHECK(answer == 1234);
	send(fd, BC_FREE_BUFFER, &reply.data.ptr.buffer, sizeof(reply.data.ptr.buffer));
}

int main(int argc, char **argv)
{
	const char *name = argc > 1 ? argv[1] : "binder64";
	struct flat_binder_object manager = {
		.flags = FLAT_BINDER_FLAG_ACCEPTS_FDS | FLAT_BINDER_FLAG_TXN_SECURITY_CTX,
	};
	struct binder_transaction_data_secctx in;
	struct binder_transaction_data tr, reply = { 0 };
	const struct binder_fd_object *file;
	const struct binder_buffer_object *text;
	static const uint32_t answer = 1234;
	char got[4], label[128];
	int fd, status, drop;
	pid_t child;

	alarm(20); /* a lost wake-up must not hang the caller */
	fd = open_binder(name);
	CHECK(ioctl(fd, BINDER_SET_CONTEXT_MGR_EXT, &manager) == 0);
	send(fd, BC_ENTER_LOOPER, "", 0);

	child = fork();
	CHECK(child >= 0);
	if (child == 0) {
		alarm(20);
		client(name);
		_exit(0);
	}

	wait_for(fd, BR_TRANSACTION_SEC_CTX, &in, sizeof(in));
	tr = in.transaction_data;
	CHECK(in.secctx && !strncmp((const char *)(uintptr_t)in.secctx, "u:r:", 4));
	/* a copy: the buffer it is in is freed below */
	snprintf(label, sizeof(label), "%s", (const char *)(uintptr_t)in.secctx);
	CHECK(tr.code == 42 && tr.sender_pid == child);
	file = (void *)(uintptr_t)tr.data.ptr.buffer;
	text = (const void *)(file + 1);
	CHECK(file->hdr.type == BINDER_TYPE_FD && text->hdr.type == BINDER_TYPE_PTR);
	CHECK(read(file->fd, got, 4) == 4 && !memcmp(got, "pipe", 4));
	CHECK(text->length == sizeof(TEXT) && !strcmp((char *)(uintptr_t)text->buffer, TEXT));
	close(file->fd);

	send(fd, BC_FREE_BUFFER, &tr.data.ptr.buffer, sizeof(tr.data.ptr.buffer));
	reply.data_size = sizeof(answer);
	reply.data.ptr.buffer = U(&answer);
	send(fd, BC_REPLY, &reply, sizeof(reply));
	wait_for(fd, BR_TRANSACTION_COMPLETE, NULL, 0);
	CHECK(waitpid(child, &status, 0) == child && status == 0);

	/* the freed pages are on the shrinker's list now; make the kernel reclaim them */
	drop = open("/proc/sys/vm/drop_caches", O_WRONLY);
	CHECK(drop >= 0 && write(drop, "2", 1) == 1);
	printf("PASS %s: protocol 8, call, label %s, fd, buffer, reply, shrink\n", name,
	       label);
	return 0;
}
