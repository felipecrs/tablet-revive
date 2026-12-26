// SPDX-License-Identifier: GPL-2.0
/*
 * Stream from the camera under the test kernel, which has no media-ctl: give the MIPI CSI-2
 * receiver the sensor's format, set the sensor's controls, capture, and print what arrived.
 *
 *   capture [-p] [-e exposure] [-g gain] [-n frames] [-t seconds per frame] [-o last-frame.raw]
 *
 * -g is the sensor's whole gain in 1/64, from 64 to 256 (1x to 4x).
 * -p turns on the sensor's test pattern and prints a few pixels. Without -p and -o only
 * statistics come out, nothing of the picture.
 */

#include <dirent.h>
#include <fcntl.h>
#include <linux/media-bus-format.h>
#include <linux/v4l2-subdev.h>
#include <linux/videodev2.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/select.h>
#include <unistd.h>

#define WIDTH 640
#define HEIGHT 480
#define BUFFERS 4

static void die(const char *what)
{
	perror(what);
	exit(1);
}

static void xioctl(int fd, unsigned long request, void *arg, const char *what)
{
	if (ioctl(fd, request, arg) < 0)
		die(what);
}

/* Open the /dev node whose name in sysfs contains "wanted" */
static int open_named(const char *wanted)
{
	DIR *dir = opendir("/sys/class/video4linux");
	struct dirent *entry;
	char path[300], name[64];

	if (!dir)
		die("/sys/class/video4linux");
	while ((entry = readdir(dir))) {
		FILE *file;

		snprintf(path, sizeof(path), "/sys/class/video4linux/%s/name", entry->d_name);
		file = fopen(path, "r");
		if (!file)
			continue;
		if (!fgets(name, sizeof(name), file))
			name[0] = 0;
		fclose(file);
		if (strstr(name, wanted)) {
			int fd;

			snprintf(path, sizeof(path), "/dev/%s", entry->d_name);
			fd = open(path, O_RDWR);
			if (fd < 0)
				die(path);
			closedir(dir);
			return fd;
		}
	}
	fprintf(stderr, "no video node named %s\n", wanted);
	exit(1);
}

static void set_control(int fd, uint32_t id, int value, const char *what)
{
	struct v4l2_control control = { .id = id, .value = value };

	xioctl(fd, VIDIOC_S_CTRL, &control, what);
}

/* One frame: the range and the mean of each of the four Bayer positions */
static void print_frame(const uint16_t *pixels, int dump)
{
	static const char *const channel[] = { "B ", "Gb", "Gr", "R " };
	unsigned int x, y, c;

	for (c = 0; c < 4; c++) {
		unsigned long sum = 0;
		unsigned int low = 0xffff, high = 0;

		for (y = c / 2; y < HEIGHT; y += 2)
			for (x = c % 2; x < WIDTH; x += 2) {
				unsigned int value = pixels[y * WIDTH + x];

				sum += value;
				low = value < low ? value : low;
				high = value > high ? value : high;
			}
		printf("%s min %u max %u mean %lu\n", channel[c], low, high,
		       sum / (WIDTH * HEIGHT / 4));
	}
	if (!dump)
		return;
	/* two lines of pixels across the frame */
	for (y = HEIGHT / 2; y < HEIGHT / 2 + 2; y++) {
		printf("line %u:", y);
		for (x = 0; x < WIDTH; x += 40)
			printf(" %u %u", pixels[y * WIDTH + x], pixels[y * WIDTH + x + 1]);
		printf("\n");
	}
}

int main(int argc, char **argv)
{
	struct v4l2_subdev_format sink = {
		.which = V4L2_SUBDEV_FORMAT_ACTIVE,
		.format = { .width = WIDTH, .height = HEIGHT, .code = MEDIA_BUS_FMT_SBGGR10_1X10 },
	};
	struct v4l2_format format = {
		.type = V4L2_BUF_TYPE_VIDEO_CAPTURE,
		.fmt.pix = { .width = WIDTH, .height = HEIGHT, .pixelformat = V4L2_PIX_FMT_SBGGR10 },
	};
	struct v4l2_requestbuffers request = {
		.count = BUFFERS, .type = V4L2_BUF_TYPE_VIDEO_CAPTURE, .memory = V4L2_MEMORY_MMAP,
	};
	int type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
	int pattern = 0, exposure = -1, gain = -1, frames = 30, wait = 3, option, i;
	const char *output = NULL;
	int video, sensor, receiver;
	void *map[BUFFERS];
	struct timeval first = { 0 };
	uint32_t first_sequence = 0;

	while ((option = getopt(argc, argv, "pe:g:n:t:o:")) != -1) {
		switch (option) {
		case 'p': pattern = 1; break;
		case 'e': exposure = atoi(optarg); break;
		case 'g': gain = atoi(optarg); break;
		case 'n': frames = atoi(optarg); break;
		case 't': wait = atoi(optarg); break;
		case 'o': output = optarg; break;
		default: return 2;
		}
	}

	sensor = open_named("gc030a");
	receiver = open_named("mipi-csi2");
	video = open_named("sun8i-a50-csi");

	set_control(sensor, V4L2_CID_TEST_PATTERN, pattern, "test pattern");
	if (exposure >= 0)
		set_control(sensor, V4L2_CID_EXPOSURE, exposure, "exposure");
	if (gain >= 0)
		set_control(sensor, V4L2_CID_ANALOGUE_GAIN, gain, "gain");
	xioctl(receiver, VIDIOC_SUBDEV_S_FMT, &sink, "receiver format");
	xioctl(video, VIDIOC_S_FMT, &format, "video format");
	xioctl(video, VIDIOC_REQBUFS, &request, "buffers");

	for (i = 0; i < BUFFERS; i++) {
		struct v4l2_buffer buffer = { .type = type, .memory = V4L2_MEMORY_MMAP, .index = i };

		xioctl(video, VIDIOC_QUERYBUF, &buffer, "query buffer");
		map[i] = mmap(NULL, buffer.length, PROT_READ | PROT_WRITE, MAP_SHARED, video,
			      buffer.m.offset);
		if (map[i] == MAP_FAILED)
			die("mmap");
		/* a value the sensor cannot send: an untouched buffer shows */
		memset(map[i], 0xff, buffer.length);
		xioctl(video, VIDIOC_QBUF, &buffer, "queue buffer");
	}
	xioctl(video, VIDIOC_STREAMON, &type, "stream on");

	for (i = 0; i < frames; i++) {
		struct v4l2_buffer buffer = { .type = type, .memory = V4L2_MEMORY_MMAP };
		struct timeval timeout = { .tv_sec = wait };
		fd_set set;

		FD_ZERO(&set);
		FD_SET(video, &set);
		if (select(video + 1, &set, NULL, NULL, &timeout) <= 0) {
			fprintf(stderr, "no frame %d within %d s\n", i, wait);
			return 1;
		}
		xioctl(video, VIDIOC_DQBUF, &buffer, "dequeue buffer");
		if (i == 0) {
			first = buffer.timestamp;
			first_sequence = buffer.sequence;
		}
		if (i == frames - 1) {
			double seconds = buffer.timestamp.tv_sec - first.tv_sec +
					 (buffer.timestamp.tv_usec - first.tv_usec) / 1e6;

			printf("%d frames, sequence %u to %u, %.2f fps\n", frames, first_sequence,
			       buffer.sequence, seconds > 0 ? (frames - 1) / seconds : 0);
			print_frame(map[buffer.index], pattern);
			if (output) {
				FILE *file = fopen(output, "wb");

				if (!file || fwrite(map[buffer.index], 2, WIDTH * HEIGHT, file) !=
						     WIDTH * HEIGHT || fclose(file))
					die(output);
			}
		}
		xioctl(video, VIDIOC_QBUF, &buffer, "requeue buffer");
	}
	xioctl(video, VIDIOC_STREAMOFF, &type, "stream off");
	return 0;
}
