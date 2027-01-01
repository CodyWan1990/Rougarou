{ package }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.rougarou;
in
{
  options.programs.rougarou = {
    enable = lib.mkEnableOption "the Rougarou Wayland desktop session";

    package = lib.mkOption {
      type = lib.types.package;
      default = package pkgs;
      defaultText = lib.literalExpression "the Rougarou package from this flake";
      description = "The Rougarou package used for the login session.";
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];
    services.displayManager.sessionPackages = [ cfg.package ];
    systemd.packages = [ cfg.package ];

    security.polkit.enable = lib.mkDefault true;
    services.gnome.gnome-keyring.enable = lib.mkDefault true;
    services.pipewire = {
      enable = lib.mkDefault true;
      pulse.enable = lib.mkDefault true;
    };

    xdg.portal = {
      enable = lib.mkDefault true;
      configPackages = [ cfg.package ];
      extraPortals = with pkgs; [
        xdg-desktop-portal-gtk
        xdg-desktop-portal-wlr
      ];
    };

    environment.etc."xdg/xdg-desktop-portal-wlr/Rougarou".source =
      "${cfg.package}/etc/xdg/xdg-desktop-portal-wlr/Rougarou";
  };
}
