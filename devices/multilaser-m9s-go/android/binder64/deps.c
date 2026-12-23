// SPDX-License-Identifier: GPL-2.0
/*
 * The functions binder needs that the stock kernel does not export. They are looked up by name
 * before the driver starts, so a missing one refuses the load instead of crashing later.
 */
#include <linux/capability.h>
#include <linux/fdtable.h>
#include <linux/kallsyms.h>
#include <linux/mm.h>
#include <linux/module.h>
#include <linux/sched.h>
#include <linux/security.h>

int __init binder_init(void);

/* X(return type, name, parameters, arguments) */
#define DEPS(X)                                                                                \
	X(int, __alloc_fd, (struct files_struct *f, unsigned s, unsigned e, unsigned fl),      \
	  (f, s, e, fl))                                                                       \
	X(void, __fd_install, (struct files_struct *f, unsigned fd, struct file *file),        \
	  (f, fd, file))                                                                       \
	X(int, __close_fd, (struct files_struct *f, unsigned fd), (f, fd))                     \
	X(struct files_struct *, get_files_struct, (struct task_struct *t), (t))               \
	X(void, put_files_struct, (struct files_struct *f), (f))                               \
	X(void, mmput_async, (struct mm_struct *mm), (mm))                                     \
	X(struct sighand_struct *, __lock_task_sighand,                                        \
	  (struct task_struct *t, unsigned long *flags), (t, flags))                           \
	X(bool, has_capability_noaudit, (struct task_struct *t, int cap), (t, cap))            \
	X(void, zap_page_range,                                                                \
	  (struct vm_area_struct *vma, unsigned long a, unsigned long n, struct zap_details *d), \
	  (vma, a, n, d))                                                                      \
	X(int, security_binder_set_context_mgr, (struct task_struct *mgr), (mgr))              \
	X(int, security_binder_transaction, (struct task_struct *a, struct task_struct *b),    \
	  (a, b))                                                                              \
	X(int, security_binder_transfer_binder, (struct task_struct *a, struct task_struct *b), \
	  (a, b))                                                                              \
	X(int, security_binder_transfer_file,                                                  \
	  (struct task_struct *a, struct task_struct *b, struct file *file), (a, b, file))

#define SHIM(ret, name, params, args)        \
	static ret(*name##_fn) params;       \
	ret name params                      \
	{                                    \
		return name##_fn args;       \
	}
DEPS(SHIM)

/* a lookup can also find this module's own shim, which would recurse forever */
#define RESOLVE(ret, name, params, args)                          \
	name##_fn = (void *)kallsyms_lookup_name(#name);          \
	if (!name##_fn || name##_fn == name) {                    \
		pr_err("binder64: the kernel has no %s\n", #name); \
		return -ENOENT;                                   \
	}

static int __init binder64_init(void)
{
	DEPS(RESOLVE)
	return binder_init();
}
module_init(binder64_init);
