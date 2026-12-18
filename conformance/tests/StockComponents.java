import java.io.PrintStream;
import java.lang.reflect.Modifier;
import java.util.jar.JarFile;
import peersim.core.Control;
import peersim.core.Node;
import peersim.core.Protocol;
import peersim.dynamics.NodeInitializer;
import peersim.edsim.NextCycleEvent;
import peersim.edsim.PriorityQ;
import peersim.util.ExtendedRandom;

class StockComponents {
    public static void main(String[] args) throws Exception {
        Class<?>[] types = {Protocol.class, Control.class, NodeInitializer.class,
                            NextCycleEvent.class, Node.class, PriorityQ.class, ExtendedRandom.class, PrintStream.class};
        String[] roles = {"protocol", "control", "node_initializer", "next_cycle",
                          "node", "eventqueue", "random", "stdout"};
        try (var jar = new JarFile(args[0])) {
            for (var entry : jar.stream().filter(e -> e.getName().endsWith(".class")).toList()) {
                String name = entry.getName().replace('/', '.').replaceFirst("\\.class$", "");
                Class<?> cls = Class.forName(name, false, StockComponents.class.getClassLoader());
                if (!Modifier.isPublic(cls.getModifiers()) || Modifier.isAbstract(cls.getModifiers())) {
                    continue;
                }
                try {
                    cls.getConstructor(String.class);
                } catch (NoSuchMethodException e) {
                    continue;
                }
                boolean component = false;
                for (int i = 0; i < types.length; i++) {
                    if (types[i].isAssignableFrom(cls)) {
                        System.out.println(name + "\t" + roles[i]);
                        component = true;
                    }
                }
                if (!component) {
                    System.out.println(name + "\tother");
                }
            }
        }
    }
}
