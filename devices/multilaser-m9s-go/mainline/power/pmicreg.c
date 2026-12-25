// SPDX-License-Identifier: GPL-2.0
/* Test only: read or write AXP223 registers. Fails to load on purpose, so it can run again. */
#include <linux/module.h>
#include <linux/of.h>
#include <linux/of_platform.h>
#include <linux/platform_device.h>
#include <linux/regmap.h>

static int reg;
module_param(reg, int, 0);
static int val = -1;
module_param(val, int, 0);
static int mask = 0xff;
module_param(mask, int, 0);
static int count = 1;
module_param(count, int, 0);

static int __init pmicreg_init(void)
{
	struct device_node *np;
	struct platform_device *pdev;
	struct regmap *map;
	unsigned int v;
	int i;

	np = of_find_compatible_node(NULL, NULL, "x-powers,axp221-battery-power-supply");
	pdev = np ? of_find_device_by_node(np) : NULL;
	map = pdev ? dev_get_regmap(pdev->dev.parent, NULL) : NULL;
	if (!map)
		return -ENODEV;

	if (val >= 0)
		regmap_update_bits(map, reg, mask, val);
	/* the coulomb counters are not in the driver's volatile list */
	regcache_cache_bypass(map, true);
	for (i = 0; i < count; i++) {
		regmap_read(map, reg + i, &v);
		pr_info("pmic %02x=%02x\n", reg + i, v);
	}
	regcache_cache_bypass(map, false);

	return -EAGAIN;
}
module_init(pmicreg_init);
MODULE_LICENSE("GPL");
