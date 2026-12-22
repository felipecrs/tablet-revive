# make -C <stock 4.9.56 kernel tree> M=$PWD ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf- modules
obj-m := crashdump.o
# the tracer hook would import __gnu_mcount_nc, which needs a matching symbol version
CFLAGS_REMOVE_crashdump.o := -pg
# no unwind tables: they would import __aeabi_unwind_cpp_pr1, which needs a matching symbol version
ccflags-y := -fno-unwind-tables -fno-asynchronous-unwind-tables
