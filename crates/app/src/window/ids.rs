//! The numbers of all that a person can use in the window. None stands twice, whichever page
//! it is on, so an event is about one thing only.

/// The places of the pages in the list on the left.
pub const STATUS: usize = 0;
pub const CHARACTERS: usize = 1;
pub const HOME_ASSISTANT: usize = 2;
pub const LOG: usize = 3;
pub const SETTINGS: usize = 4;

// What a headline can offer. Some of it stands on other pages too.
pub const READ_NOTICE: u16 = 1;
pub const LINK: u16 = 2;
pub const CHOOSE: u16 = 3;
pub const MY_DATA: u16 = 4;
pub const COPY_REPORT: u16 = 5;
pub const REPAIR: u16 = 6;
pub const START_READER: u16 = 7;
pub const WHERE_TO_GET: u16 = 8;
pub const TIME_SETTINGS: u16 = 9;
pub const LOOK_AT_HOME_ASSISTANT: u16 = 10;
pub const QUIT: u16 = 11;
pub const LOOK_AT_SETTINGS: u16 = 12;

// Status, below the headline.
pub const SEE_SENT: u16 = 20;
pub const BACK: u16 = 21;
pub const SHEET: u16 = 22;

// Linking.
pub const LABEL: u16 = 30;
pub const BEGIN: u16 = 31;
pub const NOT_NOW: u16 = 32;
pub const OPEN_AGAIN: u16 = 33;
pub const CANCEL: u16 = 34;
pub const PAGE_ADDRESS: u16 = 35;
pub const COPY_ADDRESS: u16 = 36;
pub const CODE: u16 = 37;
pub const GO_ON: u16 = 38;
/// About the number of the try.
pub const YES: u16 = 39;
pub const NO: u16 = 40;
pub const TRY_AGAIN: u16 = 41;
pub const LINKED: u16 = 42;

// Characters. The first four are about the id of a character.
pub const SEE_FIRST: u16 = 50;
pub const SEND: u16 = 51;
pub const DO_NOT_SEND: u16 = 52;
pub const LIST: u16 = 53;
pub const SEND_NEW: u16 = 54;
pub const OPTIONS: u16 = 55;

// Home Assistant.
pub const ADDRESS: u16 = 61;
pub const KEY: u16 = 62;
pub const CONNECT: u16 = 63;
pub const KEEP: u16 = 64;
pub const TEST: u16 = 65;
pub const CHANGE: u16 = 66;
pub const TURN_OFF: u16 = 67;

// Log.
pub const ROWS: u16 = 70;
pub const LOOK_AGAIN: u16 = 71;

// Settings.
pub const SIGN_IN: u16 = 80;
pub const TELL_OF_NEW: u16 = 81;
pub const SHARE: u16 = 82;
pub const UNLINK: u16 = 83;
pub const REMOVE: u16 = 84;
pub const LET_OTHERS_READ: u16 = 85;
pub const STOP_OTHERS: u16 = 86;

// The menu of the icon has numbers of its own.
pub const MENU_OPEN: u16 = 1;
pub const MENU_MY_DATA: u16 = 2;
pub const MENU_QUIT: u16 = 3;
