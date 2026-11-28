// OxIDE's Application runs in Maven builds (D-467), run with Java's source
// launcher: `java OxideRun.java <classpath file> <classes folder> <mvn…>
// -- <java…>`. Runs the Maven command (compile and
// `dependency:build-classpath` into the classpath file), then the program
// with `@CP@` in its arguments replaced by the classes folder and that
// classpath. Input and output are the program's; its exit code is ours.

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

public class OxideRun {
    public static void main(String[] args) throws Exception {
        Path cpFile = Path.of(args[0]);
        String classes = args[1];
        List<String> build = new ArrayList<>();
        List<String> run = new ArrayList<>();
        boolean after = false;
        for (int i = 2; i < args.length; i++) {
            if (!after && args[i].equals("--")) {
                after = true;
            } else {
                (after ? run : build).add(args[i]);
            }
        }
        Files.deleteIfExists(cpFile);
        int code = new ProcessBuilder(build).inheritIO().start().waitFor();
        if (code != 0) {
            System.exit(code);
        }
        String deps = Files.exists(cpFile) ? Files.readString(cpFile).trim() : "";
        String cp = deps.isEmpty() ? classes : classes + java.io.File.pathSeparator + deps;
        List<String> program = new ArrayList<>();
        for (String a : run) {
            program.add(a.equals("@CP@") ? cp : a);
        }
        Process p = new ProcessBuilder(program).inheritIO().start();
        Runtime.getRuntime().addShutdownHook(new Thread(p::destroy));
        System.exit(p.waitFor());
    }
}
