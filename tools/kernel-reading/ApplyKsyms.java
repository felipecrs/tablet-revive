// Pre-script: ApplyKsyms.java <ksyms.txt>: label every kernel text symbol and create a function there.
import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.Address;
import ghidra.program.model.symbol.SourceType;
import java.nio.file.Files;
import java.nio.file.Paths;

public class ApplyKsyms extends GhidraScript {
  @Override
  public void run() throws Exception {
    int n = 0, f = 0;
    for (String line : Files.readAllLines(Paths.get(getScriptArgs()[0]))) {
      String[] p = line.split(" ");
      Address a = toAddr(Long.parseLong(p[0], 16));
      try {
        currentProgram.getSymbolTable().createLabel(a, p[1], SourceType.IMPORTED); n++;
        if (getFunctionAt(a) == null) { disassemble(a); if (createFunction(a, p[1]) != null) f++; }
      } catch (Exception e) { }
    }
    println("ApplyKsyms: " + n + " labels, " + f + " functions");
  }
}
