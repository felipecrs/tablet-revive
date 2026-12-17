// Headless: DumpDecomp.java <out file> <function name>... (or ALL). Writes Ghidra's C for each function.
import ghidra.app.script.GhidraScript;
import ghidra.app.decompiler.DecompInterface;
import ghidra.app.decompiler.DecompileResults;
import ghidra.program.model.listing.Function;
import ghidra.program.model.listing.FunctionIterator;
import java.io.PrintWriter;
import java.util.HashSet;
import java.util.Set;

public class DumpDecomp extends GhidraScript {
  @Override
  public void run() throws Exception {
    String[] a = getScriptArgs();
    Set<String> want = new HashSet<>();
    boolean all = false;
    for (int i = 1; i < a.length; i++) { if (a[i].equals("ALL")) all = true; else want.add(a[i]); }
    DecompInterface ifc = new DecompInterface();
    ifc.openProgram(currentProgram);
    int done = 0, failed = 0;
    try (PrintWriter out = new PrintWriter(a[0], "UTF-8")) {
      FunctionIterator it = currentProgram.getFunctionManager().getFunctions(true);
      while (it.hasNext()) {
        Function f = it.next();
        boolean hit = all || want.contains(f.getName()); if (!hit) for (String w : want) if (w.endsWith("*") && f.getName().startsWith(w.substring(0, w.length() - 1))) hit = true; if (!hit) continue;
        DecompileResults r = ifc.decompileFunction(f, 60, monitor);
        out.println("// ==== " + f.getName() + " @ " + f.getEntryPoint());
        if (r.decompileCompleted()) { out.println(r.getDecompiledFunction().getC()); done++; }
        else { out.println("// FAILED: " + r.getErrorMessage()); failed++; }
      }
    }
    println("DumpDecomp: " + done + " decompiled, " + failed + " failed");
  }
}
