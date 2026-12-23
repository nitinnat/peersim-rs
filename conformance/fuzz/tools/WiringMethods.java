import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.file.Files;
import java.nio.file.Paths;

/**
 * Lists every public method on the oracle's classpath that WireByMethod would accept: static,
 * a peersim.graph.Graph first, then int, long or double arguments and optionally a Random last.
 * Usage: java WiringMethods.java crates/peersim-core/src/classpath.txt
 */
public class WiringMethods {
	public static void main(String[] args) throws Exception {
		Class<?> graph = Class.forName("peersim.graph.Graph");
		for (String name : Files.readAllLines(Paths.get(args[0]))) {
			Class<?> c;
			try {
				c = Class.forName(name, false, WiringMethods.class.getClassLoader());
			} catch (Throwable e) {
				System.out.println("# cannot load " + name + ": " + e);
				continue;
			}
			Method[] methods;
			try {
				methods = c.getMethods();
			} catch (Throwable e) {
				System.out.println("# cannot list " + name + ": " + e);
				continue;
			}
			for (Method m : methods) {
				Class<?>[] p = m.getParameterTypes();
				if (p.length < 1 || !p[0].isAssignableFrom(graph) || !Modifier.isStatic(m.getModifiers())) continue;
				boolean ok = true;
				for (int i = 1; i < p.length; i++)
					ok &= p[i] == int.class || p[i] == long.class || p[i] == double.class
						|| (i == p.length - 1 && p[i].isAssignableFrom(java.util.Random.class));
				long same = java.util.Arrays.stream(methods).filter(o -> o.getName().equals(m.getName())).count();
				if (ok) System.out.println(name + "\t" + m.getName() + "\t" + (same > 1 ? "overloaded" : "unique"));
			}
		}
	}
}
