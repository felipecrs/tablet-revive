/** Run by inside.sh with dalvikvm: ART starts, allocates enough to collect garbage, and prints. */
public class Hello {
    public static void main(String[] args) {
        byte[] last = null;
        for (int i = 0; i < 5000; i++) {
            last = new byte[64 * 1024];
        }
        System.gc();
        System.out.println("hello from ART " + System.getProperty("java.vm.version")
                + " (" + System.getProperty("os.arch") + "), allocated " + 5000 * last.length / 1048576
                + " MB and collected");
    }
}
