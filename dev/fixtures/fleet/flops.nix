{
  tags.server = "Runs services that other machines use.";

  machines.web1 = {
    class = "nixos";
    system = "x86_64-linux";
    targetHost = "root@web1.example";
    tags = [ "server" ];
    modules = [ ./web1 ];
  };

  machines.laptop = {
    class = "darwin";
    system = "aarch64-darwin";
    modules = [ ./laptop ];
  };

  machines.ext = {
    class = "nixos";
    system = "x86_64-linux";
    targetHost = "root@ext.example";
    tags = [ "server" ];
    external = true;
    confirmTimeout = 60;
  };
}
