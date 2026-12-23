/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Both binder sources include this after the kernel headers, so it also fills in what the
 * stock 4.9.56 lacks. Tracepoints are left out: the built-in driver registers these names.
 */
#ifndef BINDER64_TRACE_H
#define BINDER64_TRACE_H

#include <linux/poll.h>
#include <linux/sched.h>

static inline bool mmget_still_valid(struct mm_struct *mm)
{
	return likely(!mm->core_state);
}

static inline void wake_up_pollfree(wait_queue_head_t *wq)
{
	__wake_up(wq, TASK_NORMAL, 0, (void *)(POLLHUP | POLLFREE));
}

#define trace_binder_alloc_lru_end(...) do {} while (0)
#define trace_binder_alloc_lru_start(...) do {} while (0)
#define trace_binder_alloc_page_end(...) do {} while (0)
#define trace_binder_alloc_page_start(...) do {} while (0)
#define trace_binder_command(...) do {} while (0)
#define trace_binder_free_lru_end(...) do {} while (0)
#define trace_binder_free_lru_start(...) do {} while (0)
#define trace_binder_ioctl(...) do {} while (0)
#define trace_binder_ioctl_done(...) do {} while (0)
#define trace_binder_read_done(...) do {} while (0)
#define trace_binder_return(...) do {} while (0)
#define trace_binder_set_priority(...) do {} while (0)
#define trace_binder_transaction(...) do {} while (0)
#define trace_binder_transaction_alloc_buf(...) do {} while (0)
#define trace_binder_transaction_buffer_release(...) do {} while (0)
#define trace_binder_transaction_failed_buffer_release(...) do {} while (0)
#define trace_binder_transaction_fd(...) do {} while (0)
#define trace_binder_transaction_node_to_ref(...) do {} while (0)
#define trace_binder_transaction_received(...) do {} while (0)
#define trace_binder_transaction_ref_to_node(...) do {} while (0)
#define trace_binder_transaction_ref_to_ref(...) do {} while (0)
#define trace_binder_unmap_kernel_end(...) do {} while (0)
#define trace_binder_unmap_kernel_start(...) do {} while (0)
#define trace_binder_unmap_user_end(...) do {} while (0)
#define trace_binder_unmap_user_start(...) do {} while (0)
#define trace_binder_update_page_range(...) do {} while (0)
#define trace_binder_wait_for_work(...) do {} while (0)
#define trace_binder_write_done(...) do {} while (0)

#endif
