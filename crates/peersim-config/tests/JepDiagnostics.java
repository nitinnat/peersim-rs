import java.util.Properties;
import peersim.config.ConfigContainer;

class JepDiagnostics {
    public static void main(String[] args) {
        Properties properties = new Properties();
        properties.setProperty("bad", "1/0");
        properties.setProperty("x", "2");
        ConfigContainer config = new ConfigContainer(properties, false);
        for (String expression : args) {
            System.err.println("case: " + expression);
            properties.setProperty("value", expression);
            try {
                config.getInt("value");
            } catch (RuntimeException error) {
                System.err.println(error.getClass().getName());
            }
        }
    }
}
